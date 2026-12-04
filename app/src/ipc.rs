//! The control socket's plumbing: how other `swarm` commands on this
//! device reach the running node (see `run_control_socket` in `main.rs`
//! for what's said over it).
//!
//! - **Unix:** a socket file, `~/.swarm/control.sock`, in a folder only
//!   its owner can open.
//! - **Windows:** a named pipe, `\\.\pipe\swarm-<n>`, `<n>` worked out from
//!   the data folder's path (so two data folders never share one, as two
//!   socket files wouldn't). Remote clients are refused. The pipe is made
//!   owned by this user's account, and only that account and the system
//!   may open it. As its name can be worked out (and pipes listed), a
//!   client checks the pipe it opened is owned by its own account before
//!   saying anything (a passphrase, even): another user who made one of
//!   that name first can't make it theirs.

use std::io;
use std::path::Path;

#[cfg(unix)]
mod imp {
    use super::*;
    use tokio::net::{UnixListener, UnixStream};

    pub type ServerStream = UnixStream;
    pub type ClientStream = UnixStream;

    pub struct Listener {
        socket: UnixListener,
        // Held until the socket is dropped. A second process cannot
        // replace this listener, even if both start at the same time.
        _lock: std::fs::File,
    }

    fn owned_dir(dir: &Path) -> io::Result<std::fs::Metadata> {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::symlink_metadata(dir)?;
        // A symlink is not a directory here; never chmod its target.
        if !metadata.is_dir() || metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "control directory is not owned by this user"));
        }
        Ok(metadata)
    }

    fn private_dir(dir: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        if owned_dir(dir)?.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "control directory is not private"));
        }
        Ok(())
    }

    fn lock_listener(dir: &Path) -> io::Result<std::fs::File> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        let file = std::fs::OpenOptions::new()
            .read(true).write(true).create(true).truncate(false)
            .mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join("control.lock"))?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() } {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unsafe control lock"));
        }
        // Do not unlink this file: other processes may be waiting on
        // its inode. The kernel releases the lock when the file closes.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::last_os_error());
        }
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }

    pub fn bind(dir: &Path) -> io::Result<Listener> {
        use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        owned_dir(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        private_dir(dir)?;
        let lock = lock_listener(dir)?;
        let path = dir.join("control.sock");
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_socket() => {
                if metadata.uid() != unsafe { libc::geteuid() } {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "control socket belongs to another user"));
                }
                // Older releases do not take the lock. Probe their
                // socket without blocking before removing a stale one.
                let probe = socket2::Socket::new(socket2::Domain::UNIX, socket2::Type::STREAM, None)?;
                probe.set_nonblocking(true)?;
                match probe.connect(&socket2::SockAddr::unix(&path)?) {
                    Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => std::fs::remove_file(&path)?,
                    _ => return Err(io::Error::new(io::ErrorKind::AddrInUse, "control socket is active or cannot be safely replaced")),
                }
            }
            Ok(_) => return Err(io::Error::new(io::ErrorKind::AlreadyExists, "control socket path is not a socket")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let socket = UnixListener::bind(&path)?;
        Ok(Listener { socket, _lock: lock })
    }

    /// The kernel's word for who's at the other end, on top of the
    /// folder's permissions: nothing's said to, or taken from, anyone
    /// else's process.
    fn same_user(uid: libc::uid_t) -> io::Result<()> {
        if uid == unsafe { libc::geteuid() } {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "the control socket's other end is another user's"))
        }
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn peer_uid(stream: &std::os::unix::net::UnixStream) -> io::Result<libc::uid_t> {
        use std::os::fd::AsRawFd;
        let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // Safe: an open socket, and a ucred of the length given.
        let got = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut cred).cast(), &mut len) };
        if got != 0 { Err(io::Error::last_os_error()) } else { Ok(cred.uid) }
    }

    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    fn peer_uid(stream: &std::os::unix::net::UnixStream) -> io::Result<libc::uid_t> {
        use std::os::fd::AsRawFd;
        let (mut uid, mut gid) = (0, 0);
        // Safe: an open socket, and somewhere to put its answer.
        if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 { Err(io::Error::last_os_error()) } else { Ok(uid) }
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            loop {
                let (stream, _) = self.socket.accept().await?;
                if stream.peer_cred().and_then(|c| same_user(c.uid())).is_ok() {
                    return Ok(stream);
                }
            }
        }
    }

    pub async fn connect(dir: &Path) -> io::Result<ClientStream> {
        private_dir(dir)?;
        let stream = UnixStream::connect(dir.join("control.sock")).await?;
        same_user(stream.peer_cred()?.uid())?;
        Ok(stream)
    }

    /// A blocking connection, for the commands that don't run tokio.
    pub fn connect_blocking(dir: &Path) -> io::Result<std::os::unix::net::UnixStream> {
        private_dir(dir)?;
        let stream = std::os::unix::net::UnixStream::connect(dir.join("control.sock"))?;
        same_user(peer_uid(&stream)?)?;
        Ok(stream)
    }

    pub fn describe(dir: &Path) -> String {
        dir.join("control.sock").display().to_string()
    }

    /// After the answer's written: nothing more to do on Unix — closing
    /// the socket delivers what's been written, then end-of-file.
    pub async fn finish(_stream: ServerStream, _deadline: tokio::time::Instant) -> io::Result<()> {
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_this_user_is_the_same_user() {
            let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
            let uid = peer_uid(&a).unwrap();
            assert!(same_user(uid).is_ok());
            assert_eq!(same_user(uid.wrapping_add(1)).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::time::Duration;
    use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions};

    pub type ServerStream = NamedPipeServer;
    pub type ClientStream = NamedPipeClient;

    /// The pipe for the data folder `dir`.
    fn pipe_name(dir: &Path) -> String {
        let path = dir.to_string_lossy().to_lowercase();
        let hash = path.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        format!(r"\\.\pipe\swarm-{hash:016x}")
    }

    /// The pipe instance waiting for the next connection.
    pub struct Listener {
        name: String,
        next: NamedPipeServer,
    }

    pub fn bind(dir: &Path) -> io::Result<Listener> {
        std::fs::create_dir_all(dir)?;
        let name = pipe_name(dir);
        // `first_pipe_instance`: fails if another swarm (or anyone else)
        // already has it.
        let next = create(ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true), &name)?;
        Ok(Listener { name, next })
    }

    /// An instance of the pipe, owned by this user and open to nobody
    /// else (and the system).
    fn create(options: &mut ServerOptions, name: &str) -> io::Result<NamedPipeServer> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        let sid = own::sid_string()?;
        let sddl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})(A;;GA;;;SY)").encode_utf16().chain([0]).collect();
        let mut descriptor = std::ptr::null_mut();
        // Safe: a NUL-ended string, and the descriptor it makes freed below.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut attributes = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
        // Safe: the attributes and their descriptor outlive the call.
        let made = unsafe { options.create_with_security_attributes_raw(name, &mut attributes as *mut _ as *mut _) };
        unsafe { LocalFree(descriptor) };
        made
    }

    /// This process's user, and pipes' owners checked against it.
    mod own {
        use std::io;
        use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
        use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT};
        use windows_sys::Win32::Security::{EqualSid, GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER};
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        /// This process's user: a `TOKEN_USER`, its SID inside it.
        struct User(Vec<u64>);

        impl User {
            fn get() -> io::Result<User> {
                let mut token: HANDLE = std::ptr::null_mut();
                // Safe: our own process's token, closed below.
                if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut buffer = vec![0u64; 64];
                let mut needed = 0u32;
                let ok = unsafe { GetTokenInformation(token, TokenUser, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut needed) };
                unsafe { CloseHandle(token) };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(User(buffer))
            }

            fn sid(&self) -> *mut core::ffi::c_void {
                // Safe: filled in by `GetTokenInformation` as a TOKEN_USER.
                unsafe { (*(self.0.as_ptr() as *const TOKEN_USER)).User.Sid }
            }
        }

        /// This user's SID, as SDDL writes it ("S-1-5-21-…").
        pub fn sid_string() -> io::Result<String> {
            let user = User::get()?;
            let mut text = std::ptr::null_mut();
            // Safe: a SID from the token; the string it makes freed below.
            if unsafe { ConvertSidToStringSidW(user.sid(), &mut text) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let len = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
            let sid = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
            unsafe { LocalFree(text.cast()) };
            Ok(sid)
        }

        /// That the pipe `handle` is to is owned by this user: nothing's
        /// said to one another user made.
        pub fn check(handle: HANDLE) -> io::Result<()> {
            let user = User::get()?;
            let (mut owner, mut descriptor) = (std::ptr::null_mut(), std::ptr::null_mut());
            // Safe: an open handle; the descriptor it gives freed below
            // (`owner` points into it).
            let error = unsafe { GetSecurityInfo(handle, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), &mut descriptor) };
            if error != 0 {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            let same = unsafe { EqualSid(owner, user.sid()) } != 0;
            unsafe { LocalFree(descriptor) };
            if same {
                Ok(())
            } else {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "the control pipe is another user's: not swarm's"))
            }
        }
    }

    impl Listener {
        pub async fn accept(&mut self) -> io::Result<ServerStream> {
            self.next.connect().await?;
            let fresh = create(ServerOptions::new().reject_remote_clients(true), &self.name)?;
            Ok(std::mem::replace(&mut self.next, fresh))
        }
    }

    /// `ERROR_PIPE_BUSY`: every instance is in use for a moment.
    const PIPE_BUSY: i32 = 231;

    pub async fn connect(dir: &Path) -> io::Result<ClientStream> {
        let name = pipe_name(dir);
        for _ in 0..20 {
            match ClientOptions::new().open(&name) {
                Err(e) if e.raw_os_error() == Some(PIPE_BUSY) => tokio::time::sleep(Duration::from_millis(50)).await,
                Ok(pipe) => {
                    use std::os::windows::io::AsRawHandle;
                    own::check(pipe.as_raw_handle() as _)?;
                    return Ok(pipe);
                }
                other => return other,
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "the control pipe stayed busy"))
    }

    /// A blocking connection, for the commands that don't run tokio: a
    /// named pipe opens like a file.
    pub fn connect_blocking(dir: &Path) -> io::Result<std::fs::File> {
        let name = pipe_name(dir);
        for _ in 0..20 {
            match std::fs::OpenOptions::new().read(true).write(true).open(&name) {
                Err(e) if e.raw_os_error() == Some(PIPE_BUSY) => std::thread::sleep(Duration::from_millis(50)),
                Ok(pipe) => {
                    use std::os::windows::io::AsRawHandle;
                    own::check(pipe.as_raw_handle() as _)?;
                    return Ok(pipe);
                }
                other => return other,
            }
        }
        Err(io::Error::new(io::ErrorKind::TimedOut, "the control pipe stayed busy"))
    }

    pub fn describe(dir: &Path) -> String {
        pipe_name(dir)
    }

    /// After the answer's written: waits until the other end has read it
    /// all (`FlushFileBuffers` does exactly that on a pipe) — closing the
    /// server end any sooner could throw unread data away.
    pub async fn finish(stream: ServerStream, deadline: tokio::time::Instant) -> io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use std::sync::Arc;

        // Disconnect on timeout or cancellation to release a client that
        // will not read. Keep the handle alive until the flush worker exits.
        struct Disconnect(Arc<ServerStream>);
        impl Drop for Disconnect {
            fn drop(&mut self) {
                let _ = self.0.disconnect();
            }
        }

        let stream = Disconnect(Arc::new(stream));
        let flushing = Arc::clone(&stream.0);
        let worker = tokio::task::spawn_blocking(move || {
            let ok = unsafe { windows_sys::Win32::Storage::FileSystem::FlushFileBuffers(flushing.as_raw_handle() as _) };
            if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
        });
        match tokio::time::timeout_at(deadline, worker).await {
            Ok(Ok(result)) => result,
            Ok(Err(e)) => Err(io::Error::other(e)),
            Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "control response was not read")),
        }
    }
}

pub use imp::*;

/// Reads everything until the other end closes. On Windows a closed pipe
/// reads as an error rather than end-of-file, so an error after the
/// answer counts as its end.
pub async fn read_answer<R: tokio::io::AsyncRead + Unpin>(stream: R) -> Option<String> {
    read_answer_up_to(stream, MOST_ANSWER_BYTES).await
}

/// The longest answer taken. The longest there is, a contact's posts,
/// comes to some 11 MiB at most.
pub const MOST_ANSWER_BYTES: u64 = 64 * 1024 * 1024;

/// `read_answer`, giving up on one longer than `most`.
async fn read_answer_up_to<R: tokio::io::AsyncRead + Unpin>(stream: R, most: u64) -> Option<String> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};
    let mut reader = tokio::io::BufReader::new(stream.take(most + 1));
    let mut answer = String::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line).await {
            Ok(0) => break,
            Ok(_) => answer.push_str(&line),
            Err(_) if !answer.is_empty() => break,
            Err(_) => return None,
        }
    }
    if answer.len() as u64 > most {
        return None;
    }
    Some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_answer_too_long_is_not_taken() {
        assert_eq!(read_answer_up_to(&b"OK\n12345\n"[..], 9).await.as_deref(), Some("OK\n12345\n"));
        assert_eq!(read_answer_up_to(&b"OK\n123456\n"[..], 9).await, None);
        assert_eq!(read_answer_up_to(&b"OK no newline and far too long"[..], 9).await, None);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_unsafe_control_paths() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = std::env::temp_dir().join(format!("swarm-ipc-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("real");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(connect(&dir).await.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let alias = root.join("alias");
        symlink(&dir, &alias).unwrap();
        assert!(bind(&alias).is_err());
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o755);
        let socket = dir.join("control.sock");
        std::fs::write(&socket, b"keep").unwrap();
        assert!(bind(&dir).is_err());
        assert_eq!(std::fs::read(&socket).unwrap(), b"keep");
        std::fs::remove_file(&socket).unwrap();
        let listener = bind(&dir).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        drop(listener);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_second_listener_cannot_replace_an_active_socket() {
        let dir = std::env::temp_dir().join(format!("swarm-ipc-single-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut listener = bind(&dir).unwrap();
        assert!(bind(&dir).is_err());
        let client = connect(&dir).await.unwrap();
        let server = listener.accept().await.unwrap();
        drop(server);
        drop(client);
        drop(listener);
        // The stale socket and lock file left by a stopped process
        // must not prevent the next listener from starting.
        let next = bind(&dir).unwrap();
        drop(next);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_legacy_listener_is_not_unlinked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("swarm-ipc-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = dir.join("control.sock");
        let old = tokio::net::UnixListener::bind(&path).unwrap();
        assert!(bind(&dir).is_err());
        assert!(connect(&dir).await.is_ok());
        drop(old);
        let next = bind(&dir).unwrap();
        drop(next);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // The client that never reads has to be a plain file handle: tokio's
    // pipe client starts a read as soon as it's opened, which empties the
    // pipe and lets the flush succeed.
    #[cfg(windows)]
    #[test]
    fn unread_response_does_not_hold_the_listener() {
        use std::time::Duration;
        use tokio::io::AsyncWriteExt;
        use tokio::time::{Instant, timeout};
        let dir = std::env::temp_dir().join(format!("swarm-ipc-unread-{}", std::process::id()));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let silent = runtime.block_on(async {
            let mut listener = bind(&dir).unwrap();
            let silent = connect_blocking(&dir).unwrap();
            let mut server = listener.accept().await.unwrap();
            server.write_all(b"OK\n").await.unwrap();
            let result = timeout(Duration::from_secs(3), finish(server, Instant::now() + Duration::from_millis(100))).await;
            assert_eq!(result.unwrap().unwrap_err().kind(), io::ErrorKind::TimedOut);

            let client = connect(&dir).await.unwrap();
            let mut server = listener.accept().await.unwrap();
            server.write_all(b"OK\n").await.unwrap();
            let (answer, finished) = tokio::join!(read_answer(client), finish(server, Instant::now() + Duration::from_secs(3)));
            assert_eq!(answer.as_deref(), Some("OK\n"));
            finished.unwrap();
            silent
        });
        // Dropping the runtime waits for its blocking threads, so this only
        // returns if the abandoned flush has let go, with the client still
        // connected and still silent.
        let (stopped, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(runtime);
            let _ = stopped.send(());
        });
        wait.recv_timeout(Duration::from_secs(5)).expect("the flush worker is still blocked");
        drop(silent);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
