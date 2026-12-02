//! KUMO's no-fork process launcher, using explicit spawn actions and child grants.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    io,
    os::{
        fd::{AsRawFd as _, FromRawFd as _, OwnedFd},
        unix::ffi::OsStrExt as _,
    },
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    ExecutionResult,
    processes::{ChildProcess, LaunchRequest},
};

pub(crate) type ProcessId = i32;

/// Returns the current process ID.
#[must_use]
pub fn id() -> u32 {
    std::process::id()
}

pub(crate) fn exec(_request: LaunchRequest) -> io::Error {
    io::ErrorKind::Unsupported.into()
}

// The fixed descriptor table in the NIMBUS relibc backend. No implicit parent
// descriptors survive: the child receives only LaunchRequest::open_files.
const FD_LIMIT: i32 = 64;
static PREPARE: Mutex<()> = Mutex::new(());

fn checked(status: i32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status))
    }
}

fn string(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

struct Actions(libc::posix_spawn_file_actions_t);

impl Actions {
    fn new() -> io::Result<Self> {
        // SAFETY: this opaque C storage has a valid zero representation. init
        // establishes the action list before any other operation uses it.
        let mut actions = unsafe { std::mem::zeroed() };
        // SAFETY: actions is writable, aligned storage for the C action object.
        checked(unsafe { libc::posix_spawn_file_actions_init(&raw mut actions) })?;
        Ok(Self(actions))
    }
}

impl Drop for Actions {
    fn drop(&mut self) {
        // SAFETY: new initialized this object, and it has exactly one owner.
        let _ = unsafe { libc::posix_spawn_file_actions_destroy(&raw mut self.0) };
    }
}

struct Attributes(libc::posix_spawnattr_t);

impl Attributes {
    fn new() -> io::Result<Self> {
        // SAFETY: this opaque C storage has a valid zero representation.
        let mut value = unsafe { std::mem::zeroed() };
        // SAFETY: value is writable, aligned storage for the C attributes.
        checked(unsafe { libc::posix_spawnattr_init(&raw mut value) })?;
        let mut attr = Self(value);
        // SAFETY: sigset_t is C integer storage, and sigemptyset initializes it.
        let mut empty = unsafe { std::mem::zeroed() };
        // SAFETY: empty is writable storage for a signal set.
        if unsafe { libc::sigemptyset(&raw mut empty) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: both objects are initialized; the setter copies the signal set.
        checked(unsafe { libc::posix_spawnattr_setsigmask(&raw mut attr.0, &raw const empty) })?;
        for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGPIPE] {
            // SAFETY: empty is initialized and signal is a supported signal number.
            if unsafe { libc::sigaddset(&raw mut empty, signal) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        // SAFETY: both objects are initialized; the setter copies the signal set.
        checked(unsafe { libc::posix_spawnattr_setsigdefault(&raw mut attr.0, &raw const empty) })?;
        let flags = i16::try_from(libc::POSIX_SPAWN_SETSIGMASK | libc::POSIX_SPAWN_SETSIGDEF)
            .map_err(io::Error::other)?;
        // SAFETY: attr is initialized and flags contain only supported attribute bits.
        checked(unsafe { libc::posix_spawnattr_setflags(&raw mut attr.0, flags) })?;
        Ok(attr)
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: new initialized the attributes and this is their sole owner.
        let _ = unsafe { libc::posix_spawnattr_destroy(&raw mut self.0) };
    }
}

fn duplicate_outside(
    source: i32,
    destinations: &BTreeSet<i32>,
    reserved: &mut Vec<OwnedFd>,
) -> io::Result<OwnedFd> {
    loop {
        // SAFETY: fcntl borrows source and returns a fresh descriptor on success.
        let raw = unsafe { libc::fcntl(source, libc::F_DUPFD_CLOEXEC, 3) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: raw is newly allocated and has no other owner.
        let copy = unsafe { OwnedFd::from_raw_fd(raw) };
        if !destinations.contains(&raw) {
            return Ok(copy);
        }
        // Reserve destination numbers while staging sources. Every later dup2
        // can then run in any order without overwriting another action's source.
        reserved.push(copy);
    }
}

pub(crate) fn spawn(request: LaunchRequest) -> io::Result<ChildProcess> {
    let prepare = PREPARE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let program = string(request.program.as_os_str().as_bytes())?;
    let cwd = string(request.working_dir.as_os_str().as_bytes())?;
    let arguments = std::iter::once(request.argv0.as_str())
        .chain(request.args.iter().map(String::as_str))
        .map(|arg| string(arg.as_bytes()))
        .collect::<io::Result<Vec<_>>>()?;
    let environment = request
        .env
        .iter()
        .map(|(key, value)| {
            if key.is_empty() || key.contains('=') {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            string(format!("{key}={value}").as_bytes())
        })
        .collect::<io::Result<Vec<_>>>()?;
    let mut argv = arguments
        .iter()
        .map(|s| s.as_ptr().cast_mut())
        .collect::<Vec<_>>();
    let mut envp = environment
        .iter()
        .map(|s| s.as_ptr().cast_mut())
        .collect::<Vec<_>>();
    argv.push(std::ptr::null_mut());
    envp.push(std::ptr::null_mut());
    let destinations = request
        .open_files
        .iter_fds()
        .map(|(fd, _)| fd)
        .collect::<BTreeSet<_>>();
    if destinations.iter().any(|fd| !(0..FD_LIMIT).contains(fd)) {
        return Err(io::Error::from_raw_os_error(libc::EBADF));
    }
    let mut actions = Actions::new()?;
    let mut sources = BTreeMap::<i32, OwnedFd>::new();
    let mut reserved = Vec::new();
    // SAFETY: cwd lives until after posix_spawn; actions owns an initialized list.
    checked(unsafe {
        libc::posix_spawn_file_actions_addchdir_np(&raw mut actions.0, cwd.as_ptr())
    })?;
    for (destination, file) in request.open_files.iter_fds() {
        let source = file
            .try_borrow_as_fd()
            .map_err(io::Error::other)?
            .as_raw_fd();
        if let std::collections::btree_map::Entry::Vacant(entry) = sources.entry(source) {
            entry.insert(duplicate_outside(source, &destinations, &mut reserved)?);
        }
        let staged = sources[&source].as_raw_fd();
        // SAFETY: the source stays open through spawn; destination was validated.
        checked(unsafe {
            libc::posix_spawn_file_actions_adddup2(&raw mut actions.0, staged, destination)
        })?;
    }
    drop(reserved);
    for fd in 0..FD_LIMIT {
        if destinations.contains(&fd) {
            continue;
        }
        // SAFETY: F_GETFD has no pointer argument and does not alter the descriptor.
        let present = unsafe { libc::fcntl(fd, libc::F_GETFD) } >= 0;
        if present || fd < 3 {
            // SAFETY: all copies have already been scheduled, and fd is in range.
            checked(unsafe { libc::posix_spawn_file_actions_addclose(&raw mut actions.0, fd) })?;
        }
    }
    let attributes = Attributes::new()?;
    let mut pid = 0;
    // SAFETY: all C strings, pointer arrays, action objects and staged descriptor
    // owners live through this synchronous call. KUMO copies them before returning.
    checked(unsafe {
        libc::posix_spawn(
            &raw mut pid,
            program.as_ptr(),
            &raw const actions.0,
            &raw const attributes.0,
            argv.as_ptr(),
            envp.as_ptr(),
        )
    })?;
    let kill_on_drop = request.kill_on_drop;
    drop(prepare);
    drop(request);

    // Job control is deferred on KUMO. A dedicated blocking wait lets every
    // pipeline stage launch before any is awaited, without pre_exec or fork.
    let finished = Arc::new(AtomicBool::new(false));
    let completed = Arc::clone(&finished);
    let waiter = tokio::task::spawn_blocking(move || {
        let result = wait(pid);
        completed.store(true, Ordering::Release);
        result
    });
    let guard = KillOnDrop {
        pid,
        enabled: kill_on_drop,
        finished,
    };
    let future = async move {
        let result = waiter.await.map_err(io::Error::other)?;
        drop(guard);
        result
    };
    Ok(ChildProcess::from_future(future).native_child(Some(pid), None))
}

fn wait(pid: libc::pid_t) -> io::Result<ExecutionResult> {
    loop {
        let mut status = 0;
        // SAFETY: status is writable and pid names exactly this launcher's child.
        let result = unsafe { libc::waitpid(pid, &raw mut status, 0) };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        let code = if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else if libc::WIFSIGNALED(status) {
            128 + libc::WTERMSIG(status)
        } else {
            continue;
        };
        return u8::try_from(code)
            .map(ExecutionResult::new)
            .map_err(io::Error::other);
    }
}

struct KillOnDrop {
    pid: libc::pid_t,
    enabled: bool,
    finished: Arc<AtomicBool>,
}

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if self.enabled && !self.finished.load(Ordering::Acquire) {
            // SAFETY: this pid belongs to our launched child. Its background
            // waiter continues to reap it even if the shell drops the future.
            let _ = unsafe { libc::kill(self.pid, libc::SIGKILL) };
        }
    }
}
