//! The files commands read and write (ADR 0036).
//!
//! On the desktop this is the operating system's file system: every function here is the
//! `std::fs` call it names, with nothing in between. In the browser (`wasm32`) there is no file
//! system, so commands read and write an in-memory store instead. The web shell puts the file
//! the user picked into it before a command runs (`file.open {"path": "walk.anicraft"}`) and
//! hands what the command wrote to the browser as downloads afterwards ([`take_written`]).
//! Commands keep taking paths, so one implementation serves the editor, the CLI, MCP and the
//! web build.
//!
//! The store is per thread (the browser has one), bounded ([`MAX_MEMORY_BYTES`]), and tests can
//! switch a thread to it on any platform with [`use_memory`]. So commands read and write files
//! on their own thread, never from the rayon pool (render there, write after).
//!
//! Every function here first asks [`crate::access`] whether automation roots are in force on
//! this thread (ADR 0124): an agent's commands read and write inside its roots only. A refused
//! question ("is it there?") answers no; a refused read or write is an error naming the roots.

use crate::access::{Access, check};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

/// Most bytes the in-memory store holds at once (wasm32 has 4 GiB of address space in all).
pub const MAX_MEMORY_BYTES: u64 = 1 << 30;

/// Most path components a stored file may have.
const MAX_DEPTH: usize = 64;

/// One file in the store, and who put it there.
struct MemFile {
    data: Vec<u8>,
    /// Written by a command (an export or a save), as opposed to put there by the front end.
    written: bool,
}

/// An in-memory file system: files by normalized path; folders exist where files are under them.
#[derive(Default)]
pub struct MemFs {
    files: BTreeMap<PathBuf, MemFile>,
    bytes: u64,
}

fn unsupported(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, what.to_string())
}

/// `a/./b/../c` → `a/c`, `/x` → `x`: one spelling per file. `..` above the root is refused.
fn key(path: &Path) -> io::Result<PathBuf> {
    let mut out = PathBuf::new();
    let mut depth = 0usize;
    for c in path.components() {
        match c {
            Component::Normal(n) => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(unsupported("the path is too deep"));
                }
                out.push(n);
            }
            Component::ParentDir => {
                if !out.pop() {
                    return Err(unsupported("the path leaves the root folder"));
                }
                depth = depth.saturating_sub(1);
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    if out.as_os_str().is_empty() {
        return Err(unsupported("the path names no file"));
    }
    Ok(out)
}

fn not_found(path: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{} was not found", path.display()))
}

impl MemFs {
    fn store(&mut self, path: &Path, data: Vec<u8>, written: bool) -> io::Result<()> {
        let k = key(path)?;
        let old = self.files.get(&k).map_or(0, |f| f.data.len() as u64);
        let total = self.bytes - old + data.len() as u64;
        if total > MAX_MEMORY_BYTES {
            return Err(io::Error::new(io::ErrorKind::OutOfMemory, format!("{} does not fit in memory ({} MB at most)", path.display(), MAX_MEMORY_BYTES >> 20)));
        }
        if self.is_dir(path) {
            return Err(unsupported("a folder has that name"));
        }
        self.bytes = total;
        self.files.insert(k, MemFile { data, written });
        Ok(())
    }

    /// A file from outside (the user picked it): read by commands, never handed back.
    pub fn put(&mut self, path: &Path, data: Vec<u8>) -> io::Result<()> {
        self.store(path, data, false)
    }

    /// A file a command writes (handed back by [`MemFs::take_written`]).
    pub fn write(&mut self, path: &Path, data: Vec<u8>) -> io::Result<()> {
        self.store(path, data, true)
    }

    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files.get(&key(path)?).map(|f| f.data.clone()).ok_or_else(|| not_found(path))
    }

    /// The file's first `limit` bytes at most.
    pub fn read_at_most(&self, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
        let n = usize::try_from(limit).unwrap_or(usize::MAX);
        self.files.get(&key(path)?).map(|f| f.data.iter().take(n).copied().collect()).ok_or_else(|| not_found(path))
    }

    pub fn len(&self, path: &Path) -> io::Result<u64> {
        self.files.get(&key(path)?).map(|f| f.data.len() as u64).ok_or_else(|| not_found(path))
    }

    pub fn is_file(&self, path: &Path) -> bool {
        key(path).is_ok_and(|k| self.files.contains_key(&k))
    }

    /// A folder exists while a file is inside it.
    pub fn is_dir(&self, path: &Path) -> bool {
        let Ok(k) = key(path) else { return false };
        self.files.range(k.clone()..).next().is_some_and(|(p, _)| p != &k && p.starts_with(&k))
    }

    pub fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        let (a, b) = (key(from)?, key(to)?);
        let f = self.files.remove(&a).ok_or_else(|| not_found(from))?;
        if let Some(old) = self.files.insert(b, f) {
            self.bytes -= old.data.len() as u64;
        }
        Ok(())
    }

    pub fn remove_file(&mut self, path: &Path) -> io::Result<()> {
        let f = self.files.remove(&key(path)?).ok_or_else(|| not_found(path))?;
        self.bytes -= f.data.len() as u64;
        Ok(())
    }

    /// The files directly in folder `dir`, at most `limit`.
    pub fn list(&self, dir: &Path, limit: usize) -> Vec<PathBuf> {
        let Ok(k) = key(dir) else { return Vec::new() };
        self.files.keys().filter(|p| p.parent() == Some(k.as_path())).take(limit).cloned().collect()
    }

    /// What commands wrote since the last call, in path order; the store is emptied (the
    /// front end's own files included: they have been read by then).
    pub fn take_written(&mut self) -> Vec<(PathBuf, Vec<u8>)> {
        self.bytes = 0;
        std::mem::take(&mut self.files).into_iter().filter(|(_, f)| f.written).map(|(p, f)| (p, f.data)).collect()
    }

    /// Bytes held.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

thread_local! {
    /// This thread's store, when it has one (always in the browser).
    static MEMORY: RefCell<Option<MemFs>> = RefCell::new(if cfg!(target_arch = "wasm32") { Some(MemFs::default()) } else { None });
}

/// From now on, commands on this thread read and write memory, not the disk (tests; the
/// browser always does).
pub fn use_memory() {
    MEMORY.with(|m| {
        let mut m = m.borrow_mut();
        if m.is_none() {
            *m = Some(MemFs::default());
        }
    });
}

/// Whether this thread's commands use the in-memory store.
pub fn in_memory() -> bool {
    MEMORY.with(|m| m.borrow().is_some())
}

/// Runs `f` on this thread's store; `None` when files live on disk.
fn mem<R>(f: impl FnOnce(&mut MemFs) -> R) -> Option<R> {
    MEMORY.with(|m| m.borrow_mut().as_mut().map(f))
}

/// Puts a file the user picked where a command will read it. On disk this writes the file.
pub fn put(path: &Path, data: Vec<u8>) -> io::Result<()> {
    match mem(|m| m.put(path, data.clone())) {
        Some(r) => r,
        None => std::fs::write(path, data),
    }
}

/// What commands wrote since the last call (the store is emptied). Nothing on disk.
pub fn take_written() -> Vec<(PathBuf, Vec<u8>)> {
    mem(MemFs::take_written).unwrap_or_default()
}

pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    check(path, Access::Read)?;
    mem(|m| m.read(path)).unwrap_or_else(|| std::fs::read(path))
}

/// Reads at most `limit` bytes of the file, and one more when it holds them: a result
/// longer than `limit` says the file is over it, without the rest being read.
pub fn read_bounded(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    check(path, Access::Read)?;
    let limit = limit.saturating_add(1);
    match mem(|m| m.read_at_most(path, limit)) {
        Some(r) => r,
        None => {
            let mut out = Vec::new();
            io::Read::read_to_end(&mut io::Read::take(std::fs::File::open(path)?, limit), &mut out)?;
            Ok(out)
        }
    }
}

pub fn read_to_string(path: &Path) -> io::Result<String> {
    check(path, Access::Read)?;
    match mem(|m| m.read(path)) {
        Some(r) => String::from_utf8(r?).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "the file is not UTF-8 text")),
        None => std::fs::read_to_string(path),
    }
}

pub fn write(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    check(path, Access::Write)?;
    match mem(|m| m.write(path, data.as_ref().to_vec())) {
        Some(r) => r,
        None => std::fs::write(path, data),
    }
}

/// Like [`write`], but the file must not exist yet (`O_EXCL`: a planted file or symlink makes it
/// fail instead of being written through). For the temporary file a save writes and then
/// renames over the document: its bytes are on the disk (`fsync`) before this returns, as the
/// recovery copy's are (`recovery::write_atomic`). Without that a power cut soon after the
/// rename can leave the new name on an empty file, with the old document already gone.
pub fn write_new(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    check(path, Access::Write)?;
    match mem(|m| m.write(path, data.as_ref().to_vec())) {
        Some(r) => r,
        None => write_new_disk(path, |f| {
            io::Write::write_all(f, data.as_ref())?;
            f.sync_all()
        }),
    }
}

/// A new file (never one already there) to write, seek in and read back, for a muxer that moves
/// its index to the front. On disk only: the web build exports no video.
pub fn create_new_seekable(path: &Path) -> io::Result<std::fs::File> {
    check(path, Access::Write)?;
    if in_memory() {
        return Err(unsupported("this file can only be written to disk"));
    }
    std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(path)
}

/// Creates `path` exclusively and fills it with `write`; a failure partway removes the partial
/// file, so a failed save leaves no temporary file behind. A file that was already there is
/// left alone: the exclusive create fails before anything is written or removed.
fn write_new_disk(path: &Path, write: impl FnOnce(&mut std::fs::File) -> io::Result<()>) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    match write(&mut file) {
        Ok(()) => Ok(()),
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(path);
            Err(e)
        }
    }
}

/// The file a write to `path` replaces: `path` itself, or the file its symbolic-link chain points
/// to (a relative link resolves beside the link). A link to a file that is not there yet resolves
/// to that file, so the write creates it and the link then points at it. The in-memory store has
/// no links, so there `path` stands. Saves and exports both write through links this way: renaming
/// over a link would replace it with a regular file and leave its target unchanged.
pub fn resolve_links(path: &Path) -> io::Result<PathBuf> {
    if in_memory() {
        return Ok(path.to_path_buf());
    }
    let mut target = path.to_path_buf();
    // The same bound the operating system puts on following links: forty traversals, and the
    // path they land on may still be the file itself.
    for _ in 0..40 {
        let Ok(link) = std::fs::read_link(&target) else { return Ok(target) };
        target = if link.is_absolute() { link } else { target.parent().map_or_else(|| link.clone(), |dir| dir.join(&link)) };
    }
    if std::fs::read_link(&target).is_err() {
        return Ok(target);
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} is a loop of symbolic links", path.display())))
}

/// A file written in full beside its destination but not yet put there. [`stage`] makes it and
/// [`Staged::commit`] or [`commit_all`] moves it over the destination. Dropped without a commit,
/// it removes its temporary file, so a failed export leaves the previous file and no litter.
pub struct Staged {
    dest: PathBuf,
    tmp: PathBuf,
    committed: bool,
}

/// Writes the new contents of `dest` to a hidden temporary file beside it, created exclusively
/// (`fill` writes them; on disk they are flushed and synced before this returns). Nothing at
/// `dest` changes until the [`Staged`] file is committed, so a failure in `fill` (a full disk, a
/// render or encoder error) leaves the previous file byte for byte. Links are written through, as
/// a save writes them ([`resolve_links`]).
pub fn stage<E: From<io::Error>>(dest: &Path, fill: impl FnOnce(&mut dyn io::Write) -> Result<(), E>) -> Result<Staged, E> {
    let dest = resolve_links(dest)?;
    check(&dest, Access::Write)?;
    let tmp_name = format!(".anicraft-out-{}.tmp", random_suffix());
    let tmp = dest.parent().map_or_else(|| PathBuf::from(&tmp_name), |dir| dir.join(&tmp_name));
    check(&tmp, Access::Write)?;
    if in_memory() {
        let mut data = Vec::new();
        fill(&mut data)?;
        mem(|m| m.write(&tmp, data)).unwrap_or(Ok(()))?;
        return Ok(Staged { dest, tmp, committed: false });
    }
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    // Created before `fill` runs, so a failure in `fill` removes the partial file on the way out.
    let staged = Staged { dest, tmp, committed: false };
    let mut out = io::BufWriter::new(file);
    fill(&mut out)?;
    io::Write::flush(&mut out)?;
    out.get_ref().sync_all()?;
    Ok(staged)
}

/// Writes `data` to `path` through a staged file: if the write fails, the previous file stays
/// whole and no temporary file is left (see [`stage`]).
pub fn write_staged(path: &Path, data: &[u8]) -> io::Result<()> {
    stage::<io::Error>(path, |w| io::Write::write_all(w, data))?.commit()
}

impl Staged {
    /// Puts the file at the destination, replacing what is there in one step.
    pub fn commit(mut self) -> io::Result<()> {
        self.put_in_place()
    }

    fn put_in_place(&mut self) -> io::Result<()> {
        rename(&self.tmp, &self.dest)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.committed {
            let _ = remove_file(&self.tmp);
        }
    }
}

/// Puts several staged files in place together: all of them, or none. Each old file is moved
/// aside first; if a later step fails, the files already put in place are removed and their old
/// versions moved back. A crash between the steps can leave an old version under its hidden
/// `.anicraft-old-` name beside the destination, but never a destination that mixes old and new.
pub fn commit_all(files: &mut [Staged]) -> io::Result<()> {
    if let [only] = files {
        return only.put_in_place();
    }
    let mut backs: Vec<Option<PathBuf>> = Vec::with_capacity(files.len());
    let mut failure = None;
    for f in files.iter_mut() {
        match put_aside_and_in(f) {
            Ok(back) => backs.push(back),
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }
    if let Some(e) = failure {
        // Newest first: each put-in-place file is removed, and its old version moved back.
        for (f, back) in files.iter().zip(backs.iter()).rev() {
            let _ = remove_file(&f.dest);
            if let Some(back) = back {
                let _ = rename(back, &f.dest);
            }
        }
        return Err(e);
    }
    for back in backs.into_iter().flatten() {
        let _ = remove_file(&back);
    }
    Ok(())
}

/// Moves the old file at the destination aside, then puts `f` there; the old file's new name is
/// returned, or `None` when there was no file to move. A failed put puts the old file back.
fn put_aside_and_in(f: &mut Staged) -> io::Result<Option<PathBuf>> {
    let back = if is_file(&f.dest) {
        let name = format!(".anicraft-old-{}", random_suffix());
        let back = f.dest.parent().map_or_else(|| PathBuf::from(&name), |dir| dir.join(&name));
        rename(&f.dest, &back)?;
        Some(back)
    } else {
        None
    };
    match f.put_in_place() {
        Ok(()) => Ok(back),
        Err(e) => {
            if let Some(back) = &back {
                let _ = rename(back, &f.dest);
            }
            Err(e)
        }
    }
}

/// 16 hex digits an outsider can't guess (the standard library's randomly seeded hasher), for
/// temporary file names.
pub fn random_suffix() -> String {
    use std::hash::{BuildHasher, Hasher};
    format!("{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish())
}

/// The file's size in bytes (`std::fs::metadata(path)?.len()`).
pub fn len(path: &Path) -> io::Result<u64> {
    check(path, Access::Probe)?;
    mem(|m| m.len(path)).unwrap_or_else(|| std::fs::metadata(path).map(|m| m.len()))
}

pub fn exists(path: &Path) -> bool {
    if check(path, Access::Probe).is_err() {
        return false;
    }
    mem(|m| m.is_file(path) || m.is_dir(path)).unwrap_or_else(|| path.exists())
}

/// Whether something is at `path`, without listing or reading it: `Some(true)` when there is
/// (a dangling link is an entry too), `Some(false)` when nothing is, and `None` when that can't
/// be told (automation may not probe the path, or the file system failed).
pub fn probe_exists(path: &Path) -> Option<bool> {
    if !crate::access::permitted(path, Access::Probe) {
        return None;
    }
    if let Some(there) = mem(|m| m.is_file(path) || m.is_dir(path)) {
        return Some(there);
    }
    match std::fs::symlink_metadata(path) {
        Ok(_) => Some(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// Whether `a` and `b` name the same file: the same resolved path (links, `.` and `..`, and
/// case on the case-insensitive file systems of Windows and macOS), or one existing file under
/// two names (a hard link: device and inode on Unix, volume serial and file index on Windows).
/// A path automation may not probe is never the same as another. In memory: the same
/// normalized name, and a file.
pub fn same_file(a: &Path, b: &Path) -> bool {
    let (a, b) = (identity_keys(a), identity_keys(b));
    a.iter().any(|k| b.contains(k))
}

/// One way of naming the file at a path, for telling whether two paths are one file
/// ([`same_file`]): where it resolves to (links in its folders followed, so a file not yet
/// written through a linked folder matches the same file named directly), and on Unix its
/// device and inode, and on Windows its volume serial number and file index, so a hard link's
/// other name matches too. A set of these tells many destinations apart without asking the
/// file system about every pair (a sequence's frames against Publish's other formats).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum IdentityKey {
    Resolved(PathBuf),
    #[cfg(unix)]
    Inode(u64, u64),
    #[cfg(windows)]
    FileIndex(u64, u64),
    Memory(PathBuf),
}

/// Where `path` resolves to, for a path the caller may look at: [`crate::access::resolve`]
/// without the automation roots (the caller checks those where they apply).
pub(crate) fn resolved(path: &Path) -> Option<PathBuf> {
    if in_memory() {
        return key(path).ok();
    }
    crate::access::resolve(path).ok()
}

/// The identity keys of the file at `path` (written or not): none when automation may not
/// probe the path.
pub(crate) fn identity_keys(path: &Path) -> Vec<IdentityKey> {
    identity_keys_gated(path, true)
}

/// [`identity_keys`] for the session's own document and a destination already checked
/// against the automation roots: comparing the two must not go blind because the document
/// was opened before the roots applied and lies outside them (a hard link to it inside the
/// write root is still the document). Only equality is revealed, never the file itself.
pub(crate) fn identity_keys_own(path: &Path) -> Vec<IdentityKey> {
    identity_keys_gated(path, false)
}

fn identity_keys_gated(path: &Path, gated: bool) -> Vec<IdentityKey> {
    if gated && !crate::access::permitted(path, Access::Probe) {
        return Vec::new();
    }
    if in_memory() {
        return mem(|m| m.is_file(path).then(|| key(path).ok()).flatten()).flatten().map(IdentityKey::Memory).into_iter().collect();
    }
    let mut keys = Vec::new();
    if let Some(r) = resolved(path) {
        keys.push(IdentityKey::Resolved(r));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = std::fs::metadata(path) {
            keys.push(IdentityKey::Inode(m.dev(), m.ino()));
        }
    }
    #[cfg(windows)]
    {
        // A read-only handle with the sharing Rust uses by default, so it never blocks a writer;
        // a path that can't be opened or queried has no key, as on Unix.
        if let Ok(info) = winapi_util::Handle::from_path_any(path).and_then(|h| winapi_util::file::information(&h)) {
            keys.push(IdentityKey::FileIndex(info.volume_serial_number(), info.file_index()));
        }
    }
    keys
}

pub fn is_file(path: &Path) -> bool {
    if check(path, Access::Probe).is_err() {
        return false;
    }
    mem(|m| m.is_file(path)).unwrap_or_else(|| path.is_file())
}

pub fn is_dir(path: &Path) -> bool {
    if check(path, Access::Probe).is_err() {
        return false;
    }
    mem(|m| m.is_dir(path)).unwrap_or_else(|| path.is_dir())
}

/// `path` with its `.` and `..` parts and links resolved (`std::fs::canonicalize`), for a path
/// an agent may probe. In memory, and where it can't be resolved, `None`: the caller keeps the
/// path it has.
pub fn canonicalize(path: &Path) -> Option<PathBuf> {
    if check(path, Access::Probe).is_err() || in_memory() {
        return None;
    }
    std::fs::canonicalize(path).ok()
}

/// Folders in memory exist through their files, so this only checks the name there.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    check(path, Access::Write)?;
    match mem(|m| if m.is_file(path) { Err(unsupported("a file has that name")) } else { Ok(()) }) {
        Some(r) => r,
        None => std::fs::create_dir_all(path),
    }
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    check(from, Access::Write)?;
    check(to, Access::Write)?;
    mem(|m| m.rename(from, to)).unwrap_or_else(|| std::fs::rename(from, to))
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    check(path, Access::Write)?;
    mem(|m| m.remove_file(path)).unwrap_or_else(|| std::fs::remove_file(path))
}

/// The SHA-256 of the file at `path`, as lowercase hex, or `None` where there is no file. A disk
/// file is read in fixed-size pieces, so it is never held in memory whole. Checked as a probe
/// rather than a read: a save may replace this file, so the folder it is in may be a write-only
/// automation root.
pub fn sha256_hex(path: &Path) -> io::Result<Option<String>> {
    use sha2::Digest;
    check(path, Access::Probe)?;
    if let Some(stored) = mem(|m| m.read(path)) {
        return match stored {
            Ok(bytes) => Ok(Some(format!("{:x}", sha2::Sha256::digest(&bytes)))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        };
    }
    // Only a regular file is read. The metadata is checked before opening, since opening a FIFO
    // for reading blocks; the opened handle is checked again in case the path changed meanwhile.
    let not_regular = || io::Error::new(io::ErrorKind::InvalidInput, format!("{} is not a regular file", path.display()));
    match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(not_regular()),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    let mut hash = sha2::Sha256::new();
    let mut piece = vec![0u8; 64 * 1024];
    loop {
        match std::io::Read::read(&mut file, &mut piece) {
            Ok(0) => break,
            Ok(n) => hash.update(&piece[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(Some(format!("{:x}", hash.finalize())))
}

/// The permissions of the file at `path`, or `None` where there is no file. The in-memory store
/// has no permissions, so it always answers `None`.
pub fn permissions(path: &Path) -> io::Result<Option<std::fs::Permissions>> {
    check(path, Access::Probe)?;
    if in_memory() {
        return Ok(None);
    }
    match std::fs::metadata(path) {
        Ok(meta) => Ok(Some(meta.permissions())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Sets the permissions of the file at `path` (`std::fs::set_permissions`). Nothing to set in
/// the in-memory store.
pub fn set_permissions(path: &Path, perms: std::fs::Permissions) -> io::Result<()> {
    check(path, Access::Write)?;
    if in_memory() {
        return Ok(());
    }
    std::fs::set_permissions(path, perms)
}

/// The entries of folder `dir`, at most `limit` (none if it can't be read).
pub fn list(dir: &Path, limit: usize) -> Vec<PathBuf> {
    if check(dir, Access::Read).is_err() {
        return Vec::new();
    }
    match mem(|m| m.list(dir, limit)) {
        Some(l) => l,
        None => std::fs::read_dir(dir).map(|rd| rd.take(limit).flatten().map(|e| e.path()).collect()).unwrap_or_default(),
    }
}

/// A file being written in pieces: buffered to the disk, or collected and stored on
/// [`Writer::finish`] in memory. Dropped unfinished, nothing reaches memory.
pub enum Writer {
    Disk(io::BufWriter<std::fs::File>),
    Memory(PathBuf, Vec<u8>),
}

impl Writer {
    pub fn create(path: &Path) -> io::Result<Writer> {
        check(path, Access::Write)?;
        if in_memory() {
            key(path)?;
            return Ok(Writer::Memory(path.to_path_buf(), Vec::new()));
        }
        Ok(Writer::Disk(io::BufWriter::new(std::fs::File::create(path)?)))
    }

    /// Like [`Writer::create`], but the file must not exist yet.
    pub fn create_new(path: &Path) -> io::Result<Writer> {
        check(path, Access::Write)?;
        if in_memory() {
            return Writer::create(path);
        }
        Ok(Writer::Disk(io::BufWriter::new(std::fs::OpenOptions::new().write(true).create_new(true).open(path)?)))
    }

    pub fn finish(self) -> io::Result<()> {
        match self {
            Writer::Disk(mut f) => io::Write::flush(&mut f),
            Writer::Memory(path, data) => write(&path, data),
        }
    }
}

impl io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Writer::Disk(f) => f.write(buf),
            Writer::Memory(_, data) => {
                if data.len() as u64 + buf.len() as u64 > MAX_MEMORY_BYTES {
                    return Err(io::Error::new(io::ErrorKind::OutOfMemory, "the file does not fit in memory"));
                }
                data.extend_from_slice(buf);
                Ok(buf.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Writer::Disk(f) => f.flush(),
            Writer::Memory(..) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_files_are_created_exclusively() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.tmp");
        write_new(&f, b"a").unwrap();
        assert_eq!(write_new(&f, b"b").unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(Writer::create_new(&f).err().map(|e| e.kind()), Some(io::ErrorKind::AlreadyExists));
        assert_eq!(std::fs::read(&f).unwrap(), b"a");
        assert_ne!(random_suffix(), random_suffix());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn fingerprinting_refuses_what_is_not_a_regular_file() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(sha256_hex(&dir).unwrap_err().kind(), io::ErrorKind::InvalidInput, "a folder is not hashed");
        assert_eq!(sha256_hex(&dir.join("missing.anicraft")).unwrap(), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_write_that_fails_partway_leaves_no_temporary_file() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.tmp");
        let failed = write_new_disk(&f, |file| {
            io::Write::write_all(file, b"half")?;
            Err(io::Error::other("the disk filled up"))
        });
        assert!(failed.is_err());
        assert!(!f.exists(), "the partial temporary file was left behind");
        // A file that was already there is not the failed write's to remove.
        std::fs::write(&f, b"kept").unwrap();
        assert_eq!(write_new_disk(&f, |_| Ok(())).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&f).unwrap(), b"kept");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn paths_have_one_spelling_and_stay_inside() {
        assert_eq!(key(Path::new("/a/./b/../c.txt")).unwrap(), PathBuf::from("a").join("c.txt"));
        assert_eq!(key(Path::new("c.txt")).unwrap(), key(Path::new("./c.txt")).unwrap());
        assert!(key(Path::new("../etc/passwd")).is_err());
        assert!(key(Path::new("/")).is_err());
        assert!(key(Path::new(&"a/".repeat(100))).is_err());
    }

    #[test]
    fn files_round_trip_and_folders_follow_their_files() {
        let mut m = MemFs::default();
        m.put(Path::new("in/walk.anicraft"), b"{}".to_vec()).unwrap();
        assert!(m.is_file(Path::new("in/walk.anicraft")) && m.is_dir(Path::new("in")) && !m.is_dir(Path::new("in/walk.anicraft")));
        assert!(!m.is_dir(Path::new("i")), "a prefix of a name is not a folder");
        m.write(Path::new("out/frame_0001.png"), vec![1, 2, 3]).unwrap();
        m.write(Path::new("out/frame_0002.png.tmp"), vec![4]).unwrap();
        m.rename(Path::new("out/frame_0002.png.tmp"), Path::new("out/frame_0002.png")).unwrap();
        assert_eq!(m.list(Path::new("out"), 10).len(), 2);
        assert_eq!(m.len(Path::new("out/frame_0001.png")).unwrap(), 3);
        assert_eq!(m.bytes(), 6);
        assert!(m.write(Path::new("in"), vec![]).is_err(), "a folder's name is taken");
        assert_eq!(m.read(Path::new("nope")).unwrap_err().kind(), io::ErrorKind::NotFound);
        let out = m.take_written();
        assert_eq!(out.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), vec![PathBuf::from("out").join("frame_0001.png"), PathBuf::from("out").join("frame_0002.png")]);
        assert_eq!((m.bytes(), m.is_file(Path::new("in/walk.anicraft"))), (0, false), "emptied, the picked file too");
    }

    #[test]
    fn bounded_reads_stop_one_byte_past_the_limit() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("big.bin");
        std::fs::write(&f, [7u8; 10]).unwrap();
        assert_eq!(read_bounded(&f, 4).unwrap().len(), 5, "the extra byte says the file is over the limit");
        assert_eq!(read_bounded(&f, 10).unwrap().len(), 10);
        assert_eq!(read_bounded(&f, u64::MAX).unwrap().len(), 10);
        std::fs::remove_dir_all(&dir).ok();
        let mut m = MemFs::default();
        m.put(Path::new("big.bin"), vec![7; 10]).unwrap();
        assert_eq!(m.read_at_most(Path::new("big.bin"), 5).unwrap().len(), 5);
        assert_eq!(m.read_at_most(Path::new("big.bin"), u64::MAX).unwrap().len(), 10);
        assert_eq!(m.read_at_most(Path::new("nope"), 5).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn memory_is_bounded() {
        let mut m = MemFs { bytes: MAX_MEMORY_BYTES - 2, ..MemFs::default() };
        assert_eq!(m.write(Path::new("big"), vec![0; 3]).unwrap_err().kind(), io::ErrorKind::OutOfMemory);
        m.write(Path::new("fits"), vec![0; 2]).unwrap();
        m.write(Path::new("fits"), vec![0; 1]).unwrap();
        assert_eq!(m.bytes(), MAX_MEMORY_BYTES - 1, "replacing a file counts its new size only");
    }

    #[test]
    fn a_thread_can_switch_to_memory() {
        std::thread::spawn(|| {
            assert!(!in_memory());
            use_memory();
            put(Path::new("a.txt"), b"hi".to_vec()).unwrap();
            assert_eq!(read_to_string(Path::new("a.txt")).unwrap(), "hi");
            let mut w = Writer::create(Path::new("out/b.wav")).unwrap();
            io::Write::write_all(&mut w, b"RIFF").unwrap();
            w.finish().unwrap();
            assert!(exists(Path::new("out")) && is_file(Path::new("out/b.wav")) && !Path::new("out/b.wav").exists());
            assert_eq!(take_written(), vec![(PathBuf::from("out").join("b.wav"), b"RIFF".to_vec())]);
        })
        .join()
        .unwrap();
        assert!(!in_memory(), "other threads keep the disk");
    }

    /// A write that fails partway leaves the previous file byte for byte and no temporary file.
    #[test]
    fn a_staged_write_that_fails_partway_keeps_the_old_file() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("out.png");
        std::fs::write(&f, b"old").unwrap();
        let failed = stage::<io::Error>(&f, |w| {
            io::Write::write_all(w, b"half")?;
            Err(io::Error::other("the disk filled up"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&f).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file is left");
        // A staged write that commits replaces the file, and leaves nothing else.
        write_staged(&f, b"new").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Two staged files go in place together: when the second cannot be put in place, the first
    /// goes back to its old version.
    #[test]
    fn a_pair_whose_second_file_cannot_be_put_in_place_keeps_both_old_files() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.png"), dir.join("b.json"));
        std::fs::write(&a, b"old a").unwrap();
        std::fs::create_dir(&b).unwrap();
        let mut files = vec![
            stage::<io::Error>(&a, |w| io::Write::write_all(w, b"new a")).unwrap(),
            stage::<io::Error>(&b, |w| io::Write::write_all(w, b"new b")).unwrap(),
        ];
        assert!(commit_all(&mut files).is_err());
        drop(files);
        assert_eq!(std::fs::read(&a).unwrap(), b"old a");
        assert!(b.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "no temporary or old-version file is left");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_file_is_the_same_as_its_other_spellings_and_probes_say_what_is_there() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-same-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b, c) = (dir.join("a.txt"), dir.join("b.txt"), dir.join("c.txt"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        assert!(same_file(&a, &dir.join(".").join("a.txt")), "the same path spelled another way");
        assert!(!same_file(&a, &b) && !same_file(&a, &c), "other files, and a missing one, are not the same");
        assert_eq!((probe_exists(&a), probe_exists(&c)), (Some(true), Some(false)));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn a_hard_link_is_the_same_file_and_a_dangling_link_is_an_entry() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-link-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, c) = (dir.join("a.txt"), dir.join("c.txt"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::hard_link(&a, &c).unwrap();
        assert!(same_file(&a, &c), "one file under two names");
        #[cfg(unix)]
        {
            let dangling = dir.join("dangling");
            std::os::unix::fs::symlink(dir.join("nowhere"), &dangling).unwrap();
            assert_eq!(probe_exists(&dangling), Some(true), "a link to nothing is still an entry");
            assert!(!same_file(&a, &dangling));
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_pair_that_commits_replaces_both_and_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("anicraft-vfs-{}-{}", std::process::id(), random_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.png"), dir.join("a.json"));
        std::fs::write(&a, b"old a").unwrap();
        std::fs::write(&b, b"old b").unwrap();
        let mut files = vec![
            stage::<io::Error>(&a, |w| io::Write::write_all(w, b"new a")).unwrap(),
            stage::<io::Error>(&b, |w| io::Write::write_all(w, b"new b")).unwrap(),
        ];
        commit_all(&mut files).unwrap();
        assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (b"new a".to_vec(), b"new b".to_vec()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "the old versions are gone");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_failed_staged_write_in_memory_keeps_the_old_file() {
        std::thread::spawn(|| {
            use_memory();
            put(Path::new("out/a.png"), b"old".to_vec()).unwrap();
            let failed = stage::<io::Error>(Path::new("out/a.png"), |w| {
                io::Write::write_all(w, b"half")?;
                Err(io::Error::other("the encoder stopped"))
            });
            assert!(failed.is_err());
            assert_eq!(read(Path::new("out/a.png")).unwrap(), b"old");
            assert_eq!(list(Path::new("out"), 10).len(), 1, "no temporary file is left");
            write_staged(Path::new("out/a.png"), b"new").unwrap();
            assert_eq!(read(Path::new("out/a.png")).unwrap(), b"new");
            assert_eq!(take_written(), vec![(PathBuf::from("out").join("a.png"), b"new".to_vec())], "only the committed file is handed back");
        })
        .join()
        .unwrap();
    }

    #[test]
    fn in_memory_files_are_the_same_by_their_normalized_name() {
        std::thread::spawn(|| {
            use_memory();
            put(Path::new("in/walk.anicraft"), b"{}".to_vec()).unwrap();
            assert!(same_file(Path::new("in/walk.anicraft"), Path::new("in/./walk.anicraft")));
            assert!(!same_file(Path::new("in/walk.anicraft"), Path::new("in/walk.png")));
            assert_eq!((probe_exists(Path::new("in")), probe_exists(Path::new("nope"))), (Some(true), Some(false)));
        })
        .join()
        .unwrap();
    }
}
