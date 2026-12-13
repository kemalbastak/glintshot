use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::{FileStamp, FsError, FsPort};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FsOp {
    EnsureDir,
    RequireUnlinkedDir,
    CanonicalDir,
    IsWritableDir,
    WriteNew,
    WriteAtomic,
    Read,
    Rename,
    RemoveFile,
    Exists,
    Stamp,
    Replace,
    ListFiles,
}

enum Node {
    Dir {
        private: bool,
        writable: bool,
    },
    File {
        bytes: Vec<u8>,
        private: bool,
        modified_unix_ms: u64,
    },
}

const IS_A_DIRECTORY: FsError = FsError::Other {
    kind: std::io::ErrorKind::IsADirectory,
};

#[derive(Default)]
struct State {
    nodes: BTreeMap<PathBuf, Node>,
    faults: BTreeMap<(FsOp, PathBuf), FsError>,
    calls: Vec<(FsOp, PathBuf)>,
    writes: u64,
}

impl State {
    fn put_file(&mut self, path: PathBuf, bytes: &[u8], private: bool) {
        self.writes += 1;
        self.nodes.insert(
            path,
            Node::File {
                bytes: bytes.to_vec(),
                private,
                modified_unix_ms: self.writes,
            },
        );
    }

    fn mount_root_of(&mut self, path: &Path) {
        if let Some(root) = path.ancestors().last().filter(|root| root.has_root()) {
            self.nodes.entry(root.to_path_buf()).or_insert(Node::Dir {
                private: false,
                writable: true,
            });
        }
    }

    fn enter(&mut self, op: FsOp, path: &Path) -> Result<PathBuf, FsError> {
        let path = normalize(path);
        self.mount_root_of(&path);
        self.calls.push((op, path.clone()));
        match self.faults.get(&(op, path.clone())) {
            Some(error) => Err(*error),
            None => Ok(path),
        }
    }

    fn writable_parent(&self, path: &Path) -> Result<(), FsError> {
        let parent = path.parent().ok_or(FsError::NotFound)?;
        match self.nodes.get(parent) {
            Some(Node::Dir { writable: true, .. }) => Ok(()),
            Some(Node::Dir {
                writable: false, ..
            }) => Err(FsError::PermissionDenied),
            Some(Node::File { .. }) => Err(FsError::NotADirectory),
            None => Err(FsError::NotFound),
        }
    }

    fn create_dirs(&mut self, path: &Path, private: bool) -> Result<(), FsError> {
        let ancestors: Vec<&Path> = path.ancestors().collect();
        for dir in ancestors.into_iter().rev() {
            match self.nodes.get(dir) {
                Some(Node::Dir { .. }) => {}
                Some(Node::File { .. }) => return Err(FsError::NotADirectory),
                None => {
                    self.writable_parent(dir)?;
                    self.nodes.insert(
                        dir.to_path_buf(),
                        Node::Dir {
                            private: private && dir == path,
                            writable: true,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

pub struct MockFs {
    state: Mutex<State>,
}

impl fmt::Debug for MockFs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("MockFs")
            .field("nodes", &state.nodes.len())
            .field("calls", &state.calls.len())
            .finish()
    }
}

impl Default for MockFs {
    fn default() -> Self {
        Self::new()
    }
}

impl MockFs {
    pub fn new() -> Self {
        let mut state = State::default();
        state.nodes.insert(
            PathBuf::from("/"),
            Node::Dir {
                private: false,
                writable: true,
            },
        );
        Self {
            state: Mutex::new(state),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add_dir(&self, path: &Path) {
        let path = normalize(path);
        let mut state = self.lock();
        for dir in path.ancestors() {
            state.nodes.entry(dir.to_path_buf()).or_insert(Node::Dir {
                private: false,
                writable: true,
            });
        }
    }

    pub fn set_writable(&self, path: &Path, on: bool) {
        if let Some(Node::Dir { writable, .. }) = self.lock().nodes.get_mut(&normalize(path)) {
            *writable = on;
        }
    }

    pub fn add_file(&self, path: &Path, bytes: &[u8]) {
        let path = normalize(path);
        if let Some(parent) = path.parent() {
            self.add_dir(parent);
        }
        self.lock().put_file(path, bytes, false);
    }

    pub fn set_modified(&self, path: &Path, unix_ms: u64) {
        if let Some(Node::File {
            modified_unix_ms, ..
        }) = self.lock().nodes.get_mut(&normalize(path))
        {
            *modified_unix_ms = unix_ms;
        }
    }

    pub fn fail(&self, op: FsOp, path: &Path, error: FsError) {
        self.lock().faults.insert((op, normalize(path)), error);
    }

    pub fn clear_faults(&self) {
        self.lock().faults.clear();
    }

    pub fn file(&self, path: &Path) -> Option<Vec<u8>> {
        match self.lock().nodes.get(&normalize(path)) {
            Some(Node::File { bytes, .. }) => Some(bytes.clone()),
            _ => None,
        }
    }

    pub fn is_dir(&self, path: &Path) -> bool {
        matches!(
            self.lock().nodes.get(&normalize(path)),
            Some(Node::Dir { .. })
        )
    }

    pub fn is_private(&self, path: &Path) -> Option<bool> {
        match self.lock().nodes.get(&normalize(path)) {
            Some(Node::Dir { private, .. } | Node::File { private, .. }) => Some(*private),
            None => None,
        }
    }

    pub fn files_in(&self, dir: &Path) -> Vec<PathBuf> {
        let dir = normalize(dir);
        self.lock()
            .nodes
            .iter()
            .filter(|(path, node)| {
                matches!(node, Node::File { .. }) && path.parent() == Some(dir.as_path())
            })
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub fn calls(&self) -> Vec<(FsOp, PathBuf)> {
        self.lock().calls.clone()
    }

    pub fn count(&self, op: FsOp) -> usize {
        self.lock().calls.iter().filter(|(o, _)| *o == op).count()
    }
}

impl FsPort for MockFs {
    fn ensure_dir(&self, path: &Path, private: bool) -> Result<(), FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::EnsureDir, path)?;
        state.create_dirs(&path, private)
    }

    fn require_unlinked_dir(&self, path: &Path) -> Result<(), FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::RequireUnlinkedDir, path)?;
        match state.nodes.get(&path) {
            Some(Node::Dir { .. }) => Ok(()),
            Some(Node::File { .. }) => Err(FsError::NotADirectory),
            None => Err(FsError::NotFound),
        }
    }

    fn canonical_dir(&self, path: &Path) -> Result<PathBuf, FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::CanonicalDir, path)?;
        match state.nodes.get(&path) {
            Some(Node::Dir { .. }) => Ok(path),
            Some(Node::File { .. }) => Err(FsError::NotADirectory),
            None => Err(FsError::NotFound),
        }
    }

    fn is_writable_dir(&self, path: &Path) -> Result<bool, FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::IsWritableDir, path)?;
        match state.nodes.get(&path) {
            Some(Node::Dir { writable, .. }) => Ok(*writable),
            Some(Node::File { .. }) => Err(FsError::NotADirectory),
            None => Err(FsError::NotFound),
        }
    }

    fn write_new(&self, path: &Path, bytes: &[u8], private: bool) -> Result<(), FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::WriteNew, path)?;
        state.writable_parent(&path)?;
        if state.nodes.contains_key(&path) {
            return Err(FsError::AlreadyExists);
        }
        state.put_file(path, bytes, private);
        Ok(())
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::WriteAtomic, path)?;
        state.writable_parent(&path)?;
        if let Some(Node::Dir { .. }) = state.nodes.get(&path) {
            return Err(IS_A_DIRECTORY);
        }
        state.put_file(path, bytes, true);
        Ok(())
    }

    fn read(&self, path: &Path, max_len: u64) -> Result<Vec<u8>, FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::Read, path)?;
        match state.nodes.get(&path) {
            Some(Node::File { bytes, .. }) if bytes.len() as u64 > max_len => {
                Err(FsError::TooLarge)
            }
            Some(Node::File { bytes, .. }) => Ok(bytes.clone()),
            Some(Node::Dir { .. }) => Err(IS_A_DIRECTORY),
            None => Err(FsError::NotFound),
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), FsError> {
        let mut state = self.lock();
        let from = state.enter(FsOp::Rename, from)?;
        let to = normalize(to);
        state.writable_parent(&to)?;
        let node = state.nodes.remove(&from).ok_or(FsError::NotFound)?;
        state.nodes.insert(to, node);
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> Result<(), FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::RemoveFile, path)?;
        match state.nodes.get(&path) {
            Some(Node::File { .. }) => {
                state.nodes.remove(&path);
                Ok(())
            }
            Some(Node::Dir { .. }) => Err(IS_A_DIRECTORY),
            None => Err(FsError::NotFound),
        }
    }

    fn exists(&self, path: &Path) -> Result<bool, FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::Exists, path)?;
        Ok(state.nodes.contains_key(&path))
    }

    fn stamp(&self, path: &Path) -> Result<FileStamp, FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::Stamp, path)?;
        match state.nodes.get(&path) {
            Some(Node::File {
                bytes,
                modified_unix_ms,
                ..
            }) => Ok(FileStamp {
                len: bytes.len() as u64,
                modified_unix_ms: *modified_unix_ms,
            }),
            Some(Node::Dir { .. }) => Err(IS_A_DIRECTORY),
            None => Err(FsError::NotFound),
        }
    }

    fn replace(&self, path: &Path, bytes: &[u8]) -> Result<(), FsError> {
        let mut state = self.lock();
        let path = state.enter(FsOp::Replace, path)?;
        state.writable_parent(&path)?;
        let private = match state.nodes.get(&path) {
            Some(Node::File { private, .. }) => *private,
            Some(Node::Dir { .. }) => return Err(IS_A_DIRECTORY),
            None => false,
        };
        state.put_file(path, bytes, private);
        Ok(())
    }

    fn list_files(&self, dir: &Path, max: usize) -> Result<Vec<PathBuf>, FsError> {
        let mut state = self.lock();
        let dir = state.enter(FsOp::ListFiles, dir)?;
        match state.nodes.get(&dir) {
            Some(Node::Dir { .. }) => Ok(state
                .nodes
                .iter()
                .filter(|(path, node)| {
                    matches!(node, Node::File { .. }) && path.parent() == Some(dir.as_path())
                })
                .map(|(path, _)| path.clone())
                .take(max)
                .collect()),
            Some(Node::File { .. }) => Err(FsError::NotADirectory),
            None => Err(FsError::NotFound),
        }
    }
}
