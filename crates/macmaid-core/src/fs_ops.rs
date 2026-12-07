use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs;
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::RawFd;
use std::path::{Component, Path, PathBuf};

use crate::cancellation::CancellationToken;
use crate::safety::{dirs_home, is_protected_package_name, PathSafetyError};
use crate::system::allocated_or_length;

pub struct DirFdGuard(RawFd);

impl DirFdGuard {
    pub fn fd(&self) -> RawFd {
        self.0
    }
}

impl Drop for DirFdGuard {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe {
                libc::close(self.0);
            }
        }
    }
}

/// Open every directory component without following links, pinning the parent descriptor.
///
/// Every descriptor is opened with `O_CLOEXEC` in the `open` call itself, so a child process this
/// app spawns can never inherit a descriptor that names the user's directories. The flag is part
/// of the open rather than a later `fcntl`, which would leave a window in which the descriptor is
/// inheritable.
pub fn directory_fd(path: &Path) -> io::Result<DirFdGuard> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "absolute lexical directory required",
        ));
    }

    let root_flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    let component_flags = root_flags | libc::O_NOFOLLOW;

    let root_c = CString::new("/").unwrap();
    let mut current_fd = unsafe { libc::open(root_c.as_ptr(), root_flags) };
    if current_fd < 0 {
        return Err(io::Error::last_os_error());
    }

    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(c) => {
                let bytes = c.as_bytes();
                if bytes.contains(&0) {
                    unsafe {
                        libc::close(current_fd);
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "null byte in component",
                    ));
                }
                let c_name = CString::new(bytes).unwrap();
                let next_fd = unsafe { libc::openat(current_fd, c_name.as_ptr(), component_flags) };
                unsafe {
                    libc::close(current_fd);
                }
                if next_fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                current_fd = next_fd;
            }
            _ => {
                unsafe {
                    libc::close(current_fd);
                }
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid path component in directory_fd",
                ));
            }
        }
    }

    Ok(DirFdGuard(current_fd))
}

/// A directory pinned by an open descriptor that was reached without following a symbolic link.
///
/// Every lookup after the open is relative to this descriptor, so replacing a path component with
/// a symlink cannot redirect the walk: the descriptor keeps naming the directory that was opened.
pub struct AnchoredDirectory {
    guard: DirFdGuard,
    device: u64,
    inode: u64,
}

/// What one entry of an [`AnchoredDirectory`] is, without following a final symbolic link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchoredEntryKind {
    Directory,
    File,
    Symlink,
    Other,
}

/// One entry of an [`AnchoredDirectory`], as `fstatat` with `AT_SYMLINK_NOFOLLOW` reports it.
#[derive(Clone, Copy, Debug)]
pub struct AnchoredEntry {
    pub kind: AnchoredEntryKind,
    /// Device and inode of the entry. They let a caller prove that a descriptor it opens for this
    /// name is the object it measured, so a replacement between the lookup and the open is visible
    /// instead of being traversed.
    pub device: u64,
    pub inode: u64,
    /// Allocated bytes when the filesystem reports them, otherwise the entry length.
    pub bytes: u64,
}

/// The identity a review captured for one path.
///
/// It is deliberately small and public: staging stores it in the operation, and the deletion
/// boundary compares the opened descriptor or looked-up name against it before any mutation. It is
/// not a claim that an unlink is atomic; it is the object the user reviewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetIdentity {
    pub device: u64,
    pub inode: u64,
    pub owner: u32,
    pub kind: AnchoredEntryKind,
}

impl TargetIdentity {
    /// Read the identity of an existing path without following a final symbolic link.
    pub fn of_path(path: &Path) -> io::Result<Self> {
        let meta = std::fs::symlink_metadata(path)?;
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            owner: meta.uid(),
            kind: file_kind(meta.mode() as u16),
        })
    }
}

/// Metadata of one name or one open descriptor, reduced to the identity a caller checks.
///
/// Device, inode, owner and file type are the four properties a destructive step must still see
/// before it removes something: a different device is another filesystem, a different inode is
/// another object, a different owner is not the user's data, and a different type is not the
/// directory that was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EntryIdentity {
    device: u64,
    inode: u64,
    owner: u32,
    kind: AnchoredEntryKind,
}

impl EntryIdentity {
    /// The identity `stat` reports for one name or descriptor.
    fn of(stat: &libc::stat) -> Self {
        Self {
            device: stat.st_dev as u64,
            inode: stat.st_ino,
            owner: stat.st_uid,
            kind: file_kind(stat.st_mode),
        }
    }

    /// The identity of the object an open descriptor names, never of the path it was opened from.
    fn of_descriptor(descriptor: RawFd) -> io::Result<Self> {
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(descriptor, &mut stat) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self::of(&stat))
    }

    /// The identity `fstatat` reports for one name inside `directory`, without following a final
    /// symbolic link.
    fn at(directory: RawFd, name: &CStr) -> io::Result<Self> {
        Ok(Self::of(&stat_at(directory, name)?))
    }
}

/// What kind of object a `stat` mode describes, without following a final symbolic link.
fn file_kind(mode: libc::mode_t) -> AnchoredEntryKind {
    match mode & libc::S_IFMT {
        libc::S_IFDIR => AnchoredEntryKind::Directory,
        libc::S_IFREG => AnchoredEntryKind::File,
        libc::S_IFLNK => AnchoredEntryKind::Symlink,
        _ => AnchoredEntryKind::Other,
    }
}

/// A directory stream that closes itself. `fdopendir` takes ownership of the descriptor it is
/// given, so `closedir` is the only release path.
struct DirStreamGuard(*mut libc::DIR);

impl Drop for DirStreamGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                libc::closedir(self.0);
            }
        }
    }
}

/// Duplicate a directory descriptor for `fdopendir`, close-on-exec in the same call.
///
/// `F_DUPFD_CLOEXEC` sets the flag while the duplicate is created, so there is no moment in which
/// a spawned child process could inherit a descriptor that walks the user's filesystem.
fn duplicate_for_stream(descriptor: RawFd) -> io::Result<RawFd> {
    let duplicate = unsafe { libc::fcntl(descriptor, libc::F_DUPFD_CLOEXEC, 0) };
    if duplicate < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(duplicate)
}

/// Clear this thread's `errno`, so a following call's failure cannot be confused with an earlier
/// one's.
fn clear_errno() {
    unsafe {
        *libc::__error() = 0;
    }
}

/// This thread's `errno`, read where a just-returned failure left it.
fn read_errno() -> i32 {
    unsafe { *libc::__error() }
}

/// The next name of a directory stream, or `None` at its end.
///
/// `readdir` reports end-of-directory and failure the same way, by returning NULL; only `errno`
/// tells them apart. It is cleared immediately before the call and read immediately after, because
/// a value left behind by an earlier failing system call would otherwise turn a completely read
/// directory into a read failure. The name is copied out of the stream's buffer before the next
/// call, since the buffer is reused by `readdir`.
fn cancelled_enumeration() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "operation cancelled")
}

fn next_entry_name(stream: *mut libc::DIR) -> io::Result<Option<Vec<u8>>> {
    clear_errno();
    let entry = unsafe { libc::readdir(stream) };
    if entry.is_null() {
        let errno = read_errno();
        if errno == 0 {
            return Ok(None);
        }
        return Err(io::Error::from_raw_os_error(errno));
    }
    let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
    Ok(Some(name.to_bytes().to_vec()))
}

impl AnchoredDirectory {
    /// Open `path` as a directory without following a symbolic link in any component.
    ///
    /// `directory_fd` opens every component with
    /// `openat(parent, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)`, so a symlinked
    /// ancestor or final component is refused by the kernel instead of being resolved somewhere
    /// else. No path is re-resolved after this call. The path must already be absolute and lexically
    /// normalized: `.` and `..` are refused rather than interpreted, because a descriptor-relative
    /// walk must know which component it walks.
    ///
    /// The returned identity comes from `fstat` on the descriptor that was opened, never from the
    /// path, so it describes the directory actually pinned.
    pub fn open(path: &Path) -> io::Result<Self> {
        let guard = directory_fd(path)?;
        let identity = EntryIdentity::of_descriptor(guard.fd())?;
        Ok(Self {
            guard,
            device: identity.device,
            inode: identity.inode,
        })
    }

    /// Device of the directory this descriptor names.
    pub fn device(&self) -> u64 {
        self.device
    }

    /// Inode of the directory this descriptor names.
    pub fn inode(&self) -> u64 {
        self.inode
    }

    /// The names in this directory, in the order the filesystem reports them.
    ///
    /// `fdopendir` is given a duplicate of the pinned descriptor: the stream cannot outlive the
    /// directory it reads, and closing the stream cannot close the caller's descriptor. Every name
    /// is copied out of the stream's buffers before the stream is closed. A directory changed while
    /// it is read can yield a shorter list; a name that vanishes afterwards is reported by the
    /// per-entry lookup, never skipped silently.
    ///
    /// A stream that fails part-way through is an error, never a short list: an enumeration that
    /// silently stopped early would be read as "the folder holds only these entries".
    pub fn entry_names(&self) -> io::Result<Vec<OsString>> {
        self.entry_names_cancellable(None)
    }

    /// The names in this directory, stopping cooperatively when `cancellation` is set.
    ///
    /// A wide directory can take long enough to enumerate that the user has already navigated
    /// away. The loop checks the token between names and returns [`io::ErrorKind::Interrupted`]
    /// instead of finishing a listing whose result would be refused. A caller that treats a
    /// failed enumeration as a best-effort partial result must check the token again before doing
    /// so: this error deliberately does not carry the caller's cancellation string.
    pub fn entry_names_cancellable(
        &self,
        cancellation: Option<&CancellationToken>,
    ) -> io::Result<Vec<OsString>> {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(cancelled_enumeration());
        }
        let duplicate = duplicate_for_stream(self.guard.fd())?;
        // From here on `duplicate` belongs to the stream, so only `closedir` may release it.
        let stream = unsafe { libc::fdopendir(duplicate) };
        if stream.is_null() {
            let error = io::Error::last_os_error();
            unsafe {
                libc::close(duplicate);
            }
            return Err(error);
        }
        let stream = DirStreamGuard(stream);

        let mut names = Vec::new();
        while let Some(bytes) = next_entry_name(stream.0)? {
            if cancellation.is_some_and(CancellationToken::is_cancelled) {
                return Err(cancelled_enumeration());
            }
            if bytes == b"." || bytes == b".." {
                continue;
            }
            names.push(OsString::from_vec(bytes));
        }
        Ok(names)
    }

    /// Metadata of one entry of this directory, without following a final symbolic link.
    ///
    /// `name` must be one normal path component. An empty name, `.`, `..` and any name containing
    /// `/` or a NUL byte are refused with [`io::ErrorKind::InvalidInput`] rather than interpreted,
    /// because each of them would make the `fstatat` name something other than a child of this
    /// descriptor: `..` walks to the parent, a name with a slash is resolved component by
    /// component, and a NUL byte would be truncated by the C string conversion.
    pub fn entry(&self, name: &OsStr) -> io::Result<AnchoredEntry> {
        let name = c_child_name(name)?;
        let stat = stat_at(self.guard.fd(), &name)?;
        Ok(AnchoredEntry {
            kind: file_kind(stat.st_mode),
            device: stat.st_dev as u64,
            inode: stat.st_ino as u64,
            bytes: allocated_or_length(stat.st_blocks.max(0) as u64, stat.st_size.max(0) as u64),
        })
    }

    /// Open one child directory of this directory without following a symbolic link.
    ///
    /// The `openat` is relative to the pinned descriptor and cannot escape it, and a child that
    /// was replaced by a symlink is refused by `O_NOFOLLOW` instead of being traversed. Compare the
    /// returned identity with the [`AnchoredEntry`] that was measured, so a replacement by a
    /// different directory is refused as well. The descriptor is opened close-on-exec, so a
    /// process started while it is open cannot inherit it.
    ///
    /// `name` must be one normal path component; the same rule as [`Self::entry`] applies, and an
    /// absolute name or a `..` component is refused here because `openat` would resolve it outside
    /// the pinned descriptor.
    pub fn open_child(&self, name: &OsStr) -> io::Result<Self> {
        let name = c_child_name(name)?;
        let descriptor = unsafe {
            libc::openat(
                self.guard.fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        let guard = DirFdGuard(descriptor);
        let identity = EntryIdentity::of_descriptor(guard.fd())?;
        Ok(Self {
            guard,
            device: identity.device,
            inode: identity.inode,
        })
    }
}

/// Convert one entry name into the C string that a descriptor-relative call takes.
///
/// Only a single normal basename is accepted: the name must be non-empty, must not be `.` or `..`,
/// must not contain `/` and must not contain a NUL byte. Every refused spelling would name
/// something other than one child of the pinned descriptor, so the refusal happens here, before
/// any `fstatat`, `openat` or `unlinkat` sees the name.
fn c_child_name(name: &OsStr) -> io::Result<CString> {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty entry name",
        ));
    }
    if bytes == b"." || bytes == b".." {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "relative entry name",
        ));
    }
    if bytes.contains(&b'/') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "entry name is not a single component",
        ));
    }
    CString::new(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "null byte in entry name"))
}

fn stat_at(directory: RawFd, name: &CStr) -> io::Result<libc::stat> {
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            directory,
            name.as_ptr(),
            &mut stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(stat)
}

/// Why the anchored deletion walk refuses to continue.
///
/// The rules are kept apart from `io::Error` so each one can be tested with metadata alone, without
/// a filesystem that would have to be mounted or raced into the state the rule refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecursionRefusal {
    /// The root target is not on the device of the directory that pins it, so it is a mount point
    /// below the reviewed path. Descending would destroy a filesystem the review never covered.
    RootOnAnotherDevice {
        parent_device: u64,
        root_device: u64,
    },
    /// The descriptor opened for a directory does not name the directory that was measured: a
    /// different device, inode, owner or file type.
    OpenedDirectoryChanged {
        expected: EntryIdentity,
        opened: EntryIdentity,
    },
    /// The name no longer names the directory that was measured before its contents were removed.
    DirectoryNameChanged {
        expected: EntryIdentity,
        found: EntryIdentity,
    },
    /// The opened object is not the object the review captured for this path.
    ReviewedTargetChanged {
        expected: TargetIdentity,
        found: EntryIdentity,
    },
}

impl RecursionRefusal {
    fn into_io_error(self) -> io::Error {
        let message = match self {
            Self::RootOnAnotherDevice {
                parent_device,
                root_device,
            } => format!(
                "refusing to recurse into a root on device {root_device} below a parent on device {parent_device}"
            ),
            Self::OpenedDirectoryChanged { expected, opened } => format!(
                "refusing to walk a directory that changed after it was measured: expected {expected:?}, opened {opened:?}"
            ),
            Self::DirectoryNameChanged { expected, found } => format!(
                "refusing to remove a directory that changed while it was emptied: expected {expected:?}, found {found:?}"
            ),
            Self::ReviewedTargetChanged { expected, found } => format!(
                "reviewed target changed before execution: expected device {} inode {} owner {} {:?}, found device {} inode {} owner {} {:?}",
                expected.device,
                expected.inode,
                expected.owner,
                expected.kind,
                found.device,
                found.inode,
                found.owner,
                found.kind
            ),
        };
        io::Error::new(io::ErrorKind::PermissionDenied, message)
    }
}

/// A test-only seam for the metadata the deletion guards compare.
///
/// A disposable fixture is always a directory the account owns, on the device of its parent, and
/// nothing in it is swapped while it is walked. The kernel therefore never reports the state these
/// guards exist to refuse, so a test that only calls a guard through its helper never proves that
/// the deletion walk consults it. Arming one comparison makes the walk compare a mismatched
/// identity while every other step — the open, the measurement, the refusal and the directory —
/// stays real, so a fixture that is still whole afterwards proves the guard ran before the first
/// removal. The production build has no seam: the walk compares what the kernel reported.
#[cfg(test)]
mod simulated_metadata {
    use std::cell::Cell;

    use super::EntryIdentity;

    /// The identity comparison a test asks to run against simulated metadata.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Comparison {
        /// The root target measured against the directory that pins it, as for a mount point.
        RootDevice,
        /// The opened directory descriptor measured against the identity taken before the open.
        OpenedDirectory,
        /// The regular file rechecked immediately before its unlink.
        FileIdentity,
        /// The post-condition lookup answers EACCES instead of ENOENT.
        PostConditionPermissionDenied,
    }

    thread_local! {
        static ARMED: Cell<Option<Comparison>> = const { Cell::new(None) };
    }

    /// Disarms the comparison when the test body ends, including while it panics.
    struct Disarm;

    impl Drop for Disarm {
        fn drop(&mut self) {
            ARMED.with(|armed| armed.set(None));
        }
    }

    /// Run `body` with one deletion guard comparing simulated metadata.
    pub fn with_simulated<T>(comparison: Comparison, body: impl FnOnce() -> T) -> T {
        ARMED.with(|armed| armed.set(Some(comparison)));
        let _disarm = Disarm;
        body()
    }

    /// The same object seen on another device, which is what a mount point below the path is.
    fn on_another_device(identity: EntryIdentity) -> EntryIdentity {
        EntryIdentity {
            device: identity.device.wrapping_add(1),
            ..identity
        }
    }

    /// The root target the deletion walk compares.
    pub fn root_target(identity: EntryIdentity) -> EntryIdentity {
        match ARMED.with(Cell::get) {
            Some(Comparison::RootDevice) => on_another_device(identity),
            _ => identity,
        }
    }

    /// The opened directory descriptor the deletion walk compares.
    pub fn opened_directory(identity: EntryIdentity) -> EntryIdentity {
        match ARMED.with(Cell::get) {
            Some(Comparison::OpenedDirectory) => on_another_device(identity),
            _ => identity,
        }
    }

    /// The file identity rechecked immediately before an unlink.
    pub fn file_identity(identity: EntryIdentity) -> EntryIdentity {
        match ARMED.with(Cell::get) {
            Some(Comparison::FileIdentity) => EntryIdentity {
                inode: identity.inode.wrapping_add(1),
                ..identity
            },
            _ => identity,
        }
    }

    /// A post-condition lookup a test asks to answer with permission denied. The unlink already
    /// happened, so the operation must report an unverifiable removal, not success.
    pub fn post_condition_error() -> Option<std::io::Error> {
        match ARMED.with(Cell::get) {
            Some(Comparison::PostConditionPermissionDenied) => {
                Some(std::io::Error::from_raw_os_error(libc::EACCES))
            }
            _ => None,
        }
    }
}

/// Refuse a root target that is not on the device of the directory that pins it.
///
/// The caller runs this before the first child of the root is looked at, so a mount point is
/// refused while it is still whole instead of after part of a foreign filesystem was removed.
fn require_same_device(parent_device: u64, root: EntryIdentity) -> Result<(), RecursionRefusal> {
    #[cfg(test)]
    let root = simulated_metadata::root_target(root);
    if root.device != parent_device {
        return Err(RecursionRefusal::RootOnAnotherDevice {
            parent_device,
            root_device: root.device,
        });
    }
    Ok(())
}

/// Refuse to walk a directory descriptor that is not the directory that was measured.
///
/// `expected` is what `fstatat` reported for the name before the descriptor was opened, and it was
/// always a directory, so the comparison also refuses a name that became a file or a link.
fn require_opened_directory(
    expected: EntryIdentity,
    opened: EntryIdentity,
) -> Result<(), RecursionRefusal> {
    #[cfg(test)]
    let opened = simulated_metadata::opened_directory(opened);
    if opened != expected {
        return Err(RecursionRefusal::OpenedDirectoryChanged { expected, opened });
    }
    Ok(())
}

/// Refuse a path whose opened object is not the one the review captured.
///
/// The check runs against the object actually reached through the pinned parent descriptor, after
/// any path resolution is complete, so a path swapped between review and execution is refused
/// before the first mutation through that descriptor.
fn require_reviewed_target(
    expected: Option<TargetIdentity>,
    found: EntryIdentity,
) -> Result<(), RecursionRefusal> {
    let Some(expected) = expected else {
        return Ok(());
    };
    if expected.device != found.device
        || expected.inode != found.inode
        || expected.owner != found.owner
        || expected.kind != found.kind
    {
        return Err(RecursionRefusal::ReviewedTargetChanged { expected, found });
    }
    Ok(())
}

/// Verify a name is gone. Only `ENOENT` proves removal; any other error, notably EACCES, is an
/// unverifiable result and must never be reported as a successful deletion.
fn verify_name_absent(parent_fd: RawFd, name: &CStr) -> io::Result<()> {
    #[cfg(test)]
    if let Some(error) = simulated_metadata::post_condition_error() {
        return Err(error);
    }
    let mut stat_buf: libc::stat = unsafe { std::mem::zeroed() };
    let res = unsafe {
        libc::fstatat(
            parent_fd,
            name.as_ptr(),
            &mut stat_buf,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if res == 0 {
        return Err(io::Error::other("target still exists after deletion"));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ENOENT) {
        Ok(())
    } else {
        Err(error)
    }
}

/// Refuse to remove a name that stopped naming the directory that was measured.
///
/// The recheck and the removal are two separate system calls, so this narrows the window in which
/// the name could be replaced to the gap between them. It is not an atomic name-conditional unlink
/// and must never be read as one; it fails closed by refusing the removal the moment the identity
/// differs.
fn require_name_unchanged(
    expected: EntryIdentity,
    found: EntryIdentity,
) -> Result<(), RecursionRefusal> {
    if found != expected {
        return Err(RecursionRefusal::DirectoryNameChanged { expected, found });
    }
    Ok(())
}

/// Delete one name reached through a pinned parent descriptor.
///
/// The name is measured inside the parent descriptor and the caller's `authorize` closure runs
/// before anything is removed. A directory is entered only after the target is proven to be on the
/// parent's device, so a mount point below the reviewed path is refused before a single child is
/// looked at. The contents are then removed through descriptors that are each compared with the
/// identity measured for them, and the name is measured once more before the directory itself is
/// removed. A symbolic link is removed as a link and never followed, so its target is untouched.
pub fn remove_validated_path<F>(path: &Path, authorize: F) -> io::Result<()>
where
    F: Fn() -> Result<(), PathSafetyError>,
{
    remove_validated_path_with_identity(path, None, authorize)
}

/// Delete one reviewed path, refusing an object that is not the identity the review captured.
///
/// The parent is pinned first, then the name is looked up inside that descriptor and compared with
/// `expected`. Only after that comparison does the removal begin. The recheck and the unlink are
/// still two system calls, so this narrows the replacement window but does not make unlink atomic;
/// see [`remove_validated_path`] for the recursive guarantees.
pub fn remove_validated_path_with_identity<F>(
    path: &Path,
    expected: Option<TargetIdentity>,
    authorize: F,
) -> io::Result<()>
where
    F: Fn() -> Result<(), PathSafetyError>,
{
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let c_name = CString::new(file_name.as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let dir_guard = directory_fd(parent)?;
    let dir_fd = dir_guard.fd();

    authorize().map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;

    let target = match EntryIdentity::at(dir_fd, &c_name) {
        Ok(target) => target,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    require_reviewed_target(expected, target).map_err(RecursionRefusal::into_io_error)?;
    let uid = unsafe { libc::getuid() };
    if target.owner != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "target is not owned by the current user",
        ));
    }

    if target.kind == AnchoredEntryKind::Directory {
        // The root target must sit on the device of the directory that pins it. A mount point below
        // the reviewed path is refused here, before its first child is removed.
        let parent_directory = EntryIdentity::of_descriptor(dir_fd)?;
        require_same_device(parent_directory.device, target)
            .map_err(RecursionRefusal::into_io_error)?;
        remove_dir_contents_fd(dir_fd, &c_name, target)?;

        // The name is measured again directly before the directory itself is removed, so a root
        // that was swapped for another directory is refused instead of being removed.
        let rechecked = EntryIdentity::at(dir_fd, &c_name)?;
        require_name_unchanged(target, rechecked).map_err(RecursionRefusal::into_io_error)?;
        let rmdir_res = unsafe { libc::unlinkat(dir_fd, c_name.as_ptr(), libc::AT_REMOVEDIR) };
        if rmdir_res != 0 {
            return Err(io::Error::last_os_error());
        }
    } else {
        // Re-measure immediately before the unlink. This is not an atomic name-conditional unlink:
        // a replacement in the gap can still win, but an already visible replacement is refused.
        let rechecked = EntryIdentity::at(dir_fd, &c_name)?;
        #[cfg(test)]
        let rechecked = simulated_metadata::file_identity(rechecked);
        require_name_unchanged(target, rechecked).map_err(RecursionRefusal::into_io_error)?;
        let unlink_res = unsafe { libc::unlinkat(dir_fd, c_name.as_ptr(), 0) };
        if unlink_res != 0 {
            return Err(io::Error::last_os_error());
        }
    }

    verify_name_absent(dir_fd, &c_name)
}

/// Remove every immediate child of `path` through one pinned directory descriptor.
///
/// The descriptor is opened and compared with `expected` (the object the review captured) before
/// the directory is read. Enumeration and every child removal then happen relative to that
/// descriptor, so renaming the path aside after the open can no longer redirect the operation to
/// a replacement directory. Each child is still authorized by its path for the whitelist policy,
/// ownership and device checks; failures are collected so a concurrent change after the first
/// removal is reported as a partial failure instead of a false success.
///
/// A rename between the staging check and the open is refused by the identity comparison. A swap
/// after the open is not: the pinned descriptor intentionally keeps describing the object the user
/// reviewed. This is not a claim of atomic path replacement immunity.
pub fn remove_children_of_directory<F>(
    path: &Path,
    expected: Option<TargetIdentity>,
    mut authorize: F,
) -> io::Result<()>
where
    F: FnMut(&Path) -> Result<(), PathSafetyError>,
{
    let root_guard = directory_fd(path)?;
    let root_identity = EntryIdentity::of_descriptor(root_guard.fd())?;
    require_reviewed_target(expected, root_identity).map_err(RecursionRefusal::into_io_error)?;
    let uid = unsafe { libc::getuid() };
    if root_identity.kind != AnchoredEntryKind::Directory || root_identity.owner != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "cleanup root is not a directory owned by the current user",
        ));
    }

    let dup_fd = duplicate_for_stream(root_guard.fd())?;
    let dir_stream = unsafe { libc::fdopendir(dup_fd) };
    if dir_stream.is_null() {
        let error = io::Error::last_os_error();
        unsafe {
            libc::close(dup_fd);
        }
        return Err(error);
    }
    let stream_guard = DirStreamGuard(dir_stream);
    let mut failures = Vec::new();

    while let Some(name_bytes) = next_entry_name(stream_guard.0)? {
        if name_bytes == b"." || name_bytes == b".." {
            continue;
        }
        let name = OsStr::from_bytes(&name_bytes);
        let d_name = c_child_name(name)?;
        let child = path.join(name);
        if let Err(error) = authorize(&child) {
            failures.push(format!("{}: {error}", child.display()));
            continue;
        }
        let entry = match EntryIdentity::at(root_guard.fd(), &d_name) {
            Ok(entry) => entry,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => {
                failures.push(format!("{}: {error}", child.display()));
                continue;
            }
        };
        if entry.owner != uid {
            failures.push(format!(
                "{}: nested entry is not owned by the current user",
                child.display()
            ));
            continue;
        }
        if entry.device != root_identity.device {
            failures.push(format!(
                "{}: refusing to cross a filesystem boundary",
                child.display()
            ));
            continue;
        }
        if entry.kind == AnchoredEntryKind::Directory
            && is_protected_package_name(&name.to_string_lossy())
        {
            failures.push(format!(
                "{}: refusing to enter a package or managed library",
                child.display()
            ));
            continue;
        }
        if let Err(error) = remove_entry_in_dir(root_guard.fd(), &d_name, entry) {
            failures.push(format!("{}: {error}", child.display()));
        }
    }

    // Reopening the path after the walk detects a root renamed aside while its contents were
    // removed. The contents that were deleted belong to the pinned reviewed object; this only
    // prevents reporting success for a path that no longer names it.
    let reopened = directory_fd(path)?;
    let after = EntryIdentity::of_descriptor(reopened.fd())?;
    if after != root_identity {
        return Err(RecursionRefusal::OpenedDirectoryChanged {
            expected: root_identity,
            opened: after,
        }
        .into_io_error());
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{} cache item(s) could not be removed: {}",
            failures.len(),
            failures.join("; ")
        )))
    }
}

/// Remove one measured name inside a pinned parent descriptor. Used by both the standalone and the
/// recursive paths so the identity and post-condition checks exist in exactly one place.
fn remove_entry_in_dir(parent_fd: RawFd, name: &CStr, entry: EntryIdentity) -> io::Result<()> {
    if entry.kind == AnchoredEntryKind::Directory {
        remove_dir_contents_fd(parent_fd, name, entry)?;
        let rechecked = EntryIdentity::at(parent_fd, name)?;
        require_name_unchanged(entry, rechecked).map_err(RecursionRefusal::into_io_error)?;
        if unsafe { libc::unlinkat(parent_fd, name.as_ptr(), libc::AT_REMOVEDIR) } != 0 {
            return Err(io::Error::last_os_error());
        }
    } else {
        let rechecked = EntryIdentity::at(parent_fd, name)?;
        #[cfg(test)]
        let rechecked = simulated_metadata::file_identity(rechecked);
        require_name_unchanged(entry, rechecked).map_err(RecursionRefusal::into_io_error)?;
        if unsafe { libc::unlinkat(parent_fd, name.as_ptr(), 0) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    verify_name_absent(parent_fd, name)
}

/// Remove the contents of the directory `dir_name` inside `parent_fd`.
///
/// `expected` is the identity that was measured for that name before this call. The descriptor
/// opened here is compared with it before the first child is removed, so a name that now resolves
/// to a different directory — another inode, owner or device, notably a mount point below the
/// reviewed root — fails closed instead of being emptied.
fn remove_dir_contents_fd(
    parent_fd: RawFd,
    dir_name: &CStr,
    expected: EntryIdentity,
) -> io::Result<()> {
    let child_dir_fd = unsafe {
        libc::openat(
            parent_fd,
            dir_name.as_ptr(),
            libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
        )
    };
    if child_dir_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let child_guard = DirFdGuard(child_dir_fd);
    let opened = EntryIdentity::of_descriptor(child_guard.fd())?;
    require_opened_directory(expected, opened).map_err(RecursionRefusal::into_io_error)?;

    let dup_fd = duplicate_for_stream(child_guard.fd())?;
    let dir_stream = unsafe { libc::fdopendir(dup_fd) };
    if dir_stream.is_null() {
        let error = io::Error::last_os_error();
        unsafe {
            libc::close(dup_fd);
        }
        return Err(error);
    }

    let stream_guard = DirStreamGuard(dir_stream);

    while let Some(name_bytes) = next_entry_name(stream_guard.0)? {
        if name_bytes == b"." || name_bytes == b".." {
            continue;
        }
        let d_name = c_child_name(OsStr::from_bytes(&name_bytes))?;

        let entry = EntryIdentity::at(child_guard.fd(), &d_name)?;
        if entry.owner != unsafe { libc::getuid() } {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "nested entry is not owned by the current user: {}",
                    d_name.to_string_lossy()
                ),
            ));
        }
        if entry.device != expected.device {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "refusing to cross a filesystem boundary below: {}",
                    d_name.to_string_lossy()
                ),
            ));
        }

        remove_entry_in_dir(child_guard.fd(), &d_name, entry)?;
    }

    Ok(())
}

extern "C" {
    fn renameatx_np(
        fromfd: libc::c_int,
        from: *const libc::c_char,
        tofd: libc::c_int,
        to: *const libc::c_char,
        flags: libc::c_uint,
    ) -> libc::c_int;
}

pub fn move_to_trash_exclusive<F>(path: &Path, destination: &Path, authorize: F) -> io::Result<()>
where
    F: Fn() -> Result<(), PathSafetyError>,
{
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no parent"))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let c_source_name = CString::new(file_name.as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let dest_parent = destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "destination has no parent"))?;
    let dest_file_name = destination.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "destination has no file name")
    })?;
    let c_dest_name = CString::new(dest_file_name.as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let source_dir = directory_fd(parent)?;
    authorize().map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;

    let mut source_stat: libc::stat = unsafe { std::mem::zeroed() };
    let res = unsafe {
        libc::fstatat(
            source_dir.fd(),
            c_source_name.as_ptr(),
            &mut source_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if res != 0 {
        return Err(io::Error::last_os_error());
    }

    let uid = unsafe { libc::getuid() };
    if source_stat.st_uid != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Trash target changed or is not owned by the current user",
        ));
    }
    if (source_stat.st_mode & libc::S_IFMT) == libc::S_IFLNK {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "symlink Trash target rejected",
        ));
    }

    // Both source and destination must remain pinned to no-follow directory
    // descriptors for the entire operation. TCC denial is a fail-closed error,
    // never a reason to use a path-based rename fallback.
    let trash_dir = directory_fd(dest_parent)?;
    const RENAME_EXCL: libc::c_uint = 0x00000004;
    let rename_res = unsafe {
        renameatx_np(
            source_dir.fd(),
            c_source_name.as_ptr(),
            trash_dir.fd(),
            c_dest_name.as_ptr(),
            RENAME_EXCL,
        )
    };
    if rename_res != 0 {
        return Err(describe_trash_rename_error(
            path,
            destination,
            io::Error::last_os_error(),
        ));
    }

    let mut moved_stat: libc::stat = unsafe { std::mem::zeroed() };
    let stat_res = unsafe {
        libc::fstatat(
            trash_dir.fd(),
            c_dest_name.as_ptr(),
            &mut moved_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if stat_res != 0 {
        return Err(io::Error::last_os_error());
    }
    if (source_stat.st_dev, source_stat.st_ino) != (moved_stat.st_dev, moved_stat.st_ino) {
        return Err(io::Error::other(
            "Trash target identity changed during move",
        ));
    }

    // Verify source no longer exists
    let verify_res = unsafe {
        libc::fstatat(
            source_dir.fd(),
            c_source_name.as_ptr(),
            &mut source_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
    if verify_res == 0 {
        return Err(io::Error::other("Trash source still exists after move"));
    }

    Ok(())
}

pub fn rename_exclusive<F>(source: &Path, destination: &Path, authorize: F) -> io::Result<()>
where
    F: Fn() -> Result<(), PathSafetyError>,
{
    let source_parent = source
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "source has no parent"))?;
    let source_name = source
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "source has no file name"))?;
    let destination_parent = destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "destination has no parent"))?;
    let destination_name = destination.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "destination has no file name")
    })?;

    let c_source = CString::new(source_name.as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let c_destination = CString::new(destination_name.as_bytes())
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

    let source_dir = directory_fd(source_parent)?;
    let destination_dir = directory_fd(destination_parent)?;
    authorize().map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;

    let mut source_stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            source_dir.fd(),
            c_source.as_ptr(),
            &mut source_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let uid = unsafe { libc::getuid() };
    if source_stat.st_uid != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "source is not owned by the current user",
        ));
    }
    if (source_stat.st_mode & libc::S_IFMT) == libc::S_IFLNK {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "symlink sources are not restorable",
        ));
    }

    let mut destination_stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            destination_dir.fd(),
            c_destination.as_ptr(),
            &mut destination_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "restore destination already exists",
        ));
    }

    const RENAME_EXCL: libc::c_uint = 0x00000004;
    if unsafe {
        renameatx_np(
            source_dir.fd(),
            c_source.as_ptr(),
            destination_dir.fd(),
            c_destination.as_ptr(),
            RENAME_EXCL,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }

    let mut moved_stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::fstatat(
            destination_dir.fd(),
            c_destination.as_ptr(),
            &mut moved_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    if (source_stat.st_dev, source_stat.st_ino) != (moved_stat.st_dev, moved_stat.st_ino) {
        return Err(io::Error::other(
            "restored item identity changed during move",
        ));
    }

    if unsafe {
        libc::fstatat(
            source_dir.fd(),
            c_source.as_ptr(),
            &mut source_stat,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0
    {
        return Err(io::Error::other("restore source still exists after move"));
    }

    Ok(())
}

/// Explain a cross-volume Trash move instead of falling back to permanent deletion.
///
/// macOS keeps the Trash of a non-boot volume in that volume's `.Trashes`; MacMaid only moves to
/// the home Trash, so `EXDEV` is a refusal with an actionable message, never a silent deletion.
fn describe_trash_rename_error(path: &Path, destination: &Path, error: io::Error) -> io::Error {
    if error.raw_os_error() == Some(libc::EXDEV) {
        return io::Error::new(
            io::ErrorKind::CrossesDevices,
            format!(
                "cannot move {} to {} across volumes; MacMaid never deletes permanently instead",
                path.display(),
                destination.display()
            ),
        );
    }
    error
}

pub fn unique_trash_destination(path: &Path) -> io::Result<PathBuf> {
    let home = dirs_home()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory unavailable"))?;
    let trash = home.join(".Trash");
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let name_str = file_name.to_string_lossy();

    let mut candidate = trash.join(&*name_str);
    let mut counter = 1;
    while candidate.exists() || fs::symlink_metadata(&candidate).is_ok() {
        candidate = trash.join(format!("{name_str} {counter}"));
        counter += 1;
    }
    Ok(candidate)
}

#[cfg(test)]
mod fixtures {
    use std::fs;
    use std::path::PathBuf;

    /// A temp root without symlinked ancestors, because every component is opened with `O_NOFOLLOW`.
    ///
    /// macOS keeps `TMPDIR` below the `/var` symlink, so the fixture is addressed by its canonical
    /// path instead of by the path `tempfile` created.
    pub fn anchored_root(fixture: &tempfile::TempDir) -> PathBuf {
        fs::canonicalize(fixture.path()).expect("canonical fixture root")
    }
}

#[cfg(test)]
mod close_on_exec_tests {
    use super::fixtures;
    use super::*;
    use std::fs;

    /// The per-descriptor flags `F_GETFD` reports for a descriptor that is still open.
    fn descriptor_flags(descriptor: RawFd) -> libc::c_int {
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFD) };
        assert!(
            flags >= 0,
            "F_GETFD must report the flags of an open descriptor: {}",
            io::Error::last_os_error()
        );
        flags
    }

    #[test]
    fn every_pinned_directory_descriptor_is_close_on_exec() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        fs::create_dir(root.join("child")).expect("child directory");

        // The root open plus one `openat` per path component: a descriptor a spawned process could
        // inherit would name a directory of the user's home, so none of them may be inheritable.
        let directory = AnchoredDirectory::open(&root).expect("open fixture root");
        assert_ne!(
            descriptor_flags(directory.guard.fd()) & libc::FD_CLOEXEC,
            0,
            "the pinned directory descriptor must close on exec"
        );

        let child = directory
            .open_child(OsStr::new("child"))
            .expect("open child directory");
        assert_ne!(
            descriptor_flags(child.guard.fd()) & libc::FD_CLOEXEC,
            0,
            "an opened child directory descriptor must close on exec"
        );
    }

    #[test]
    fn the_directory_stream_duplicate_is_close_on_exec() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let directory = AnchoredDirectory::open(&root).expect("open fixture root");

        // `fdopendir` reads through this duplicate, so it has to be created close-on-exec: a
        // process started during the walk must not inherit a descriptor into the directory.
        let duplicate = duplicate_for_stream(directory.guard.fd()).expect("duplicate descriptor");
        assert_ne!(
            descriptor_flags(duplicate) & libc::FD_CLOEXEC,
            0,
            "the stream duplicate must close on exec"
        );
        unsafe {
            libc::close(duplicate);
        }
    }
}

/// The three rules the deletion walk applies before it destroys anything.
///
/// A filesystem cannot be asked to produce a mount point, another owner or a swapped directory on
/// demand, so the rules are exercised with the metadata they compare: the guards are the whole
/// decision, and each test fails if its comparison is weakened or removed.
#[cfg(test)]
mod deletion_guard_tests {
    use super::*;

    const DIRECTORY: AnchoredEntryKind = AnchoredEntryKind::Directory;

    fn identity(device: u64, inode: u64, owner: u32, kind: AnchoredEntryKind) -> EntryIdentity {
        EntryIdentity {
            device,
            inode,
            owner,
            kind,
        }
    }

    #[test]
    fn a_root_on_another_device_is_refused() {
        let root = identity(7, 11, 501, DIRECTORY);
        assert_eq!(
            require_same_device(7, root),
            Ok(()),
            "a root on the parent's device is the reviewed object"
        );

        assert_eq!(
            require_same_device(7, identity(8, 11, 501, DIRECTORY)),
            Err(RecursionRefusal::RootOnAnotherDevice {
                parent_device: 7,
                root_device: 8,
            }),
            "a root on another device is a mount point below the reviewed path"
        );
    }

    #[test]
    fn an_opened_directory_must_still_be_the_measured_directory() {
        let expected = identity(7, 11, 501, DIRECTORY);
        assert_eq!(require_opened_directory(expected, expected), Ok(()));

        for (label, opened) in [
            ("another device", identity(8, 11, 501, DIRECTORY)),
            ("another inode", identity(7, 12, 501, DIRECTORY)),
            ("another owner", identity(7, 11, 502, DIRECTORY)),
            (
                "a regular file",
                identity(7, 11, 501, AnchoredEntryKind::File),
            ),
            (
                "a symbolic link",
                identity(7, 11, 501, AnchoredEntryKind::Symlink),
            ),
        ] {
            assert_eq!(
                require_opened_directory(expected, opened),
                Err(RecursionRefusal::OpenedDirectoryChanged { expected, opened }),
                "a descriptor naming {label} must not be walked"
            );
        }
    }

    #[test]
    fn a_name_must_still_name_the_measured_directory_before_removal() {
        let expected = identity(7, 11, 501, DIRECTORY);
        assert_eq!(require_name_unchanged(expected, expected), Ok(()));

        for (label, found) in [
            ("another device", identity(8, 11, 501, DIRECTORY)),
            ("another inode", identity(7, 13, 501, DIRECTORY)),
            ("another owner", identity(7, 11, 502, DIRECTORY)),
            (
                "a regular file",
                identity(7, 11, 501, AnchoredEntryKind::File),
            ),
        ] {
            assert_eq!(
                require_name_unchanged(expected, found),
                Err(RecursionRefusal::DirectoryNameChanged { expected, found }),
                "a name that became {label} must not be removed"
            );
        }
    }

    #[test]
    fn every_refusal_fails_closed() {
        let expected = identity(7, 11, 501, DIRECTORY);
        for refusal in [
            RecursionRefusal::RootOnAnotherDevice {
                parent_device: 7,
                root_device: 8,
            },
            RecursionRefusal::OpenedDirectoryChanged {
                expected,
                opened: identity(8, 11, 501, DIRECTORY),
            },
            RecursionRefusal::DirectoryNameChanged {
                expected,
                found: identity(7, 12, 501, DIRECTORY),
            },
        ] {
            assert_eq!(
                refusal.into_io_error().kind(),
                io::ErrorKind::PermissionDenied,
                "a refusal must surface as a permission error, never as a success"
            );
        }
    }
}

/// Deletion and single-basename behavior on disposable fixture directories.
///
/// Every fixture is a fresh temporary directory; nothing here touches the account's home folder,
/// and no filesystem is mounted to produce a state the tests could otherwise only race into.
#[cfg(test)]
mod deletion_fixture_tests {
    use super::fixtures;
    use super::*;
    use std::fs;

    #[test]
    fn a_disposable_directory_tree_is_removed_completely() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let target = root.join("Cache");
        fs::create_dir_all(target.join("nested/deeper")).expect("fixture tree");
        fs::write(target.join("top.bin"), vec![0u8; 4096]).expect("fixture file");
        fs::write(target.join("nested/middle.bin"), vec![0u8; 4096]).expect("fixture file");
        fs::write(target.join("nested/deeper/bottom.bin"), vec![0u8; 4096]).expect("fixture file");
        let sibling = root.join("keep.txt");
        fs::write(&sibling, b"not reviewed").expect("fixture file");

        remove_validated_path(&target, || Ok(())).expect("a disposable directory is removable");

        assert!(!target.exists(), "the reviewed root must be gone");
        assert!(
            sibling.exists(),
            "a sibling of the reviewed root must remain"
        );
    }

    /// A reviewed tree with one file at each depth, so a walk that removes anything on its way down
    /// is visible at the top level, one level below and two levels below.
    fn reviewed_tree(root: &Path) -> PathBuf {
        let target = root.join("Cache");
        fs::create_dir_all(target.join("nested/deeper")).expect("fixture tree");
        fs::write(target.join("top.bin"), vec![0x11u8; 4096]).expect("fixture file");
        fs::write(target.join("nested/middle.bin"), vec![0x22u8; 4096]).expect("fixture file");
        fs::write(target.join("nested/deeper/bottom.bin"), vec![0x33u8; 4096])
            .expect("fixture file");
        target
    }

    /// Assert that a refused deletion removed no file and truncated no file.
    fn assert_reviewed_tree_is_whole(target: &Path) {
        for (relative, byte) in [
            ("top.bin", 0x11u8),
            ("nested/middle.bin", 0x22u8),
            ("nested/deeper/bottom.bin", 0x33u8),
        ] {
            let path = target.join(relative);
            let contents = fs::read(&path).unwrap_or_else(|error| {
                panic!("{relative} must survive a refused deletion: {error}")
            });
            assert_eq!(
                contents,
                vec![byte; 4096],
                "{relative} must keep its contents"
            );
        }
    }

    #[test]
    fn a_simulated_mount_point_at_the_root_leaves_the_reviewed_tree_whole() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let target = reviewed_tree(&root);

        let error =
            simulated_metadata::with_simulated(simulated_metadata::Comparison::RootDevice, || {
                remove_validated_path(&target, || Ok(()))
            })
            .expect_err("a reviewed root that sits on another device must not be descended into");

        assert_eq!(
            error.kind(),
            io::ErrorKind::PermissionDenied,
            "the refusal must fail closed: {error}"
        );
        assert!(target.is_dir(), "the refused root must still exist");
        assert_reviewed_tree_is_whole(&target);

        // With the simulated metadata withdrawn the same tree is removable, so the refusal came
        // from the guard that was exercised and from nothing else in the fixture.
        remove_validated_path(&target, || Ok(())).expect("the fixture is removable on its own");
        assert!(!target.exists(), "the disarmed walk still deletes the tree");
    }

    #[test]
    fn a_simulated_replacement_of_the_opened_root_leaves_the_reviewed_tree_whole() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let target = reviewed_tree(&root);

        let error = simulated_metadata::with_simulated(
            simulated_metadata::Comparison::OpenedDirectory,
            || remove_validated_path(&target, || Ok(())),
        )
        .expect_err("a directory descriptor that is not the measured directory must not be walked");

        assert_eq!(
            error.kind(),
            io::ErrorKind::PermissionDenied,
            "the refusal must fail closed: {error}"
        );
        assert!(target.is_dir(), "the refused root must still exist");
        assert_reviewed_tree_is_whole(&target);

        // With the simulated metadata withdrawn the same tree is removable, so the refusal came
        // from the guard that was exercised and from nothing else in the fixture.
        remove_validated_path(&target, || Ok(())).expect("the fixture is removable on its own");
        assert!(!target.exists(), "the disarmed walk still deletes the tree");
    }

    #[test]
    fn a_symlink_inside_the_tree_is_removed_as_a_link_and_its_target_survives() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let outside = tempfile::tempdir().expect("outside fixture");
        let outside_file = outside.path().join("secret.bin");
        fs::write(&outside_file, b"outside the reviewed tree").expect("outside file");

        let target = root.join("Cache");
        fs::create_dir_all(target.join("nested")).expect("fixture tree");
        std::os::unix::fs::symlink(outside.path(), target.join("link")).expect("directory symlink");
        std::os::unix::fs::symlink(&outside_file, target.join("nested/file-link"))
            .expect("file symlink");

        remove_validated_path(&target, || Ok(())).expect("a disposable directory is removable");

        assert!(!target.exists(), "the reviewed root must be gone");
        assert!(
            outside_file.exists(),
            "a symbolic link is removed as a link and its target is never walked"
        );
    }

    #[test]
    fn an_anchored_directory_accepts_only_a_single_normal_basename() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        fs::create_dir(root.join("child")).expect("child directory");
        let directory = AnchoredDirectory::open(&root).expect("open fixture root");

        // `..` names the parent, `child/..` walks back out of the child and an absolute name leaves
        // the descriptor entirely, so each spelling would name something other than one child.
        for name in [
            "",
            ".",
            "..",
            "child/..",
            "../child",
            "/child",
            "child\u{0}",
        ] {
            let error = directory
                .entry(OsStr::new(name))
                .expect_err("a name that is not one normal basename must be refused");
            assert_eq!(
                error.kind(),
                io::ErrorKind::InvalidInput,
                "entry({name:?}) must be refused before the lookup"
            );
            let error = directory
                .open_child(OsStr::new(name))
                .err()
                .expect("a name that is not one normal basename must be refused");
            assert_eq!(
                error.kind(),
                io::ErrorKind::InvalidInput,
                "open_child({name:?}) must be refused before the open"
            );
        }

        assert_eq!(
            directory
                .entry(OsStr::new("child"))
                .expect("child entry")
                .kind,
            AnchoredEntryKind::Directory
        );
        assert!(
            directory.open_child(OsStr::new("child")).is_ok(),
            "one normal basename still names the child"
        );
    }
}

#[cfg(test)]
mod identity_boundary_tests {
    use super::fixtures;
    use super::*;
    use std::fs;

    #[test]
    fn a_simulated_file_replacement_before_unlink_is_refused() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let target = root.join("Cache");
        fs::create_dir_all(&target).expect("fixture directory");
        fs::write(target.join("data.bin"), vec![0x44u8; 4096]).expect("fixture file");

        let error = simulated_metadata::with_simulated(
            simulated_metadata::Comparison::FileIdentity,
            || remove_validated_path(&target, || Ok(())),
        )
        .expect_err("a file whose identity changed before unlink must be refused");

        assert!(
            error.to_string().contains("changed while it was emptied")
                || error.to_string().contains("changed after it was measured"),
            "{error}"
        );
        assert_eq!(
            fs::read(target.join("data.bin")).expect("file must survive"),
            vec![0x44u8; 4096],
            "the recheck must run before the unlink"
        );
    }

    #[test]
    fn a_permission_denied_post_condition_is_not_reported_as_success() {
        let fixture = tempfile::tempdir().expect("fixture");
        let root = fixtures::anchored_root(&fixture);
        let target = root.join("data.bin");
        fs::write(&target, b"reviewed").expect("fixture file");

        let error = simulated_metadata::with_simulated(
            simulated_metadata::Comparison::PostConditionPermissionDenied,
            || remove_validated_path(&target, || Ok(())),
        )
        .expect_err("an unverifiable post-condition must not be success");

        assert_eq!(
            error.kind(),
            io::ErrorKind::PermissionDenied,
            "only ENOENT proves removal; EACCES is an unverifiable result: {error}"
        );
        assert!(!target.exists(), "the unlink itself still happened");
    }
}

#[cfg(test)]
mod trash_error_tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_cross_volume_trash_move_explains_the_refusal_instead_of_deleting() {
        let error = describe_trash_rename_error(
            Path::new("/Volumes/External/reviewed.bin"),
            Path::new("/Users/tester/.Trash/reviewed.bin"),
            io::Error::from_raw_os_error(libc::EXDEV),
        );
        assert_eq!(error.kind(), io::ErrorKind::CrossesDevices);
        assert!(error.to_string().contains("across volumes"), "{error}");
        assert!(
            error.to_string().contains("never deletes permanently"),
            "{error}"
        );
    }
}
