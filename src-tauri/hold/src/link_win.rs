//! Windows: a named pipe made for the user alone, with overlapped I/O so that one thread can read
//! while another writes (CONTRACT.md §6); in-process, a loopback socket pair.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_BUSY,
    ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, OpenProcessToken, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::link::{Link, Wire};

pub(crate) struct Owned(pub(crate) HANDLE);

// SAFETY: a kernel handle may be used from any thread.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: the handle is ours and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn event() -> io::Result<Owned> {
    // SAFETY: a manual-reset event, unnamed.
    let handle = unsafe { CreateEventW(null(), 1, 0, null()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Owned(handle))
}

struct Pipe {
    /// The pipe's end, taken away by `close`: it closes, and the other end hears of it, once the
    /// I/O under way (each holding it) was cancelled, whoever still keeps this `Pipe`.
    handle: Mutex<Option<Arc<Owned>>>,
    /// The timeouts in ms; `INFINITE` for none.
    read_timeout: AtomicU32,
    write_timeout: AtomicU32,
}

fn millis(timeout: Option<Duration>) -> u32 {
    timeout.map_or(INFINITE, |t| t.as_millis().clamp(1, (INFINITE - 1) as u128) as u32)
}

impl Pipe {
    fn handle(&self) -> Option<Arc<Owned>> {
        self.handle.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn io(&self, event: &Owned, read: bool, buf: *mut u8, len: usize) -> io::Result<usize> {
        let Some(handle) = self.handle() else {
            return Err(io::ErrorKind::ConnectionAborted.into());
        };
        let len = len.min(u32::MAX as usize) as u32;
        // SAFETY: an OVERLAPPED is plain data; all zeroes is its start.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event.0;
        // SAFETY: `buf` is valid for `len` bytes until the I/O completes, which this function
        // waits for before it returns.
        let ok = unsafe {
            if read {
                ReadFile(handle.0, buf, len, null_mut(), &mut overlapped)
            } else {
                WriteFile(handle.0, buf, len, null_mut(), &mut overlapped)
            }
        };
        if ok == 0 {
            // SAFETY: reads the thread's last error.
            let error = unsafe { GetLastError() };
            if error == ERROR_BROKEN_PIPE && read {
                return Ok(0);
            }
            if error != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
        }
        // A close that came while the I/O was being issued.
        if self.handle().is_none() {
            // SAFETY: cancels this I/O; the handle is held open by our own reference.
            unsafe { CancelIoEx(handle.0, &overlapped) };
        }
        let timeout = if read { &self.read_timeout } else { &self.write_timeout }.load(Ordering::Relaxed);
        // SAFETY: waits on our event.
        if unsafe { WaitForSingleObject(event.0, timeout) } == WAIT_TIMEOUT {
            // SAFETY: cancels this I/O, then waits for it to end before `overlapped` goes.
            unsafe { CancelIoEx(handle.0, &overlapped) };
            let mut done = 0u32;
            unsafe { GetOverlappedResult(handle.0, &overlapped, &mut done, 1) };
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut done = 0u32;
        // SAFETY: the I/O has ended; reads its result.
        if unsafe { GetOverlappedResult(handle.0, &overlapped, &mut done, 1) } == 0 {
            // SAFETY: reads the thread's last error.
            let error = unsafe { GetLastError() };
            if error == ERROR_BROKEN_PIPE && read {
                return Ok(0);
            }
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        Ok(done as usize)
    }
}

impl Wire for Pipe {
    fn close(&self) {
        let handle = self.handle.lock().unwrap_or_else(|p| p.into_inner()).take();
        if let Some(handle) = handle {
            // SAFETY: cancels every I/O pending on the handle, from any thread.
            unsafe { CancelIoEx(handle.0, null()) };
        }
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_timeout.store(millis(timeout), Ordering::Relaxed);
        Ok(())
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_timeout.store(millis(timeout), Ordering::Relaxed);
        Ok(())
    }
}

struct PipeReader {
    pipe: Arc<Pipe>,
    event: Owned,
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.pipe.io(&self.event, true, buf.as_mut_ptr(), buf.len())
    }
}

struct PipeWriter {
    pipe: Arc<Pipe>,
    event: Owned,
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pipe.io(&self.event, false, buf.as_ptr() as *mut u8, buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn link(handle: Owned) -> io::Result<Link> {
    let pipe = Arc::new(Pipe {
        handle: Mutex::new(Some(Arc::new(handle))),
        read_timeout: AtomicU32::new(INFINITE),
        write_timeout: AtomicU32::new(INFINITE),
    });
    Ok(Link {
        read: Box::new(PipeReader { pipe: pipe.clone(), event: event()? }),
        write: Box::new(PipeWriter { pipe: pipe.clone(), event: event()? }),
        wire: pipe,
    })
}

/// The current user's `TOKEN_USER`, in a buffer aligned for it.
fn token_user() -> io::Result<Vec<u64>> {
    let mut token: HANDLE = null_mut();
    // SAFETY: opens our own process's token for query.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Owned(token);
    let mut size = 0u32;
    // SAFETY: asks for the size first.
    unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut size) };
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    // SAFETY: `buf` holds `size` bytes, aligned for TOKEN_USER.
    if unsafe { GetTokenInformation(token.0, TokenUser, buf.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(buf)
}

/// The SDDL string of the current user's SID.
pub fn user_sid() -> io::Result<String> {
    let buf = token_user()?;
    // SAFETY: the buffer holds a TOKEN_USER.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut text: *mut u16 = null_mut();
    // SAFETY: converts the SID; `text` is freed with LocalFree below.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `text` is a NUL-terminated wide string from the call above.
    let sid = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        sid
    };
    Ok(sid)
}

/// A security descriptor that lets the user alone at the pipe, kept for every instance.
struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is read only after it is made.
unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}

impl Descriptor {
    fn for_user() -> io::Result<Descriptor> {
        Descriptor::from_sddl(&format!("D:P(A;;GA;;;{})", user_sid()?))
    }

    fn from_sddl(sddl: &str) -> io::Result<Descriptor> {
        let sddl = wide(sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: parses our SDDL string into a descriptor we free on drop.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut())
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Descriptor(descriptor))
    }
}

pub struct Listener {
    name: Vec<u16>,
    descriptor: Descriptor,
    next: Mutex<Option<Owned>>,
}

impl Listener {
    fn instance(&self, first: bool) -> io::Result<Owned> {
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.descriptor.0,
            bInheritHandle: 0,
        };
        let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        // SAFETY: makes a pipe instance with our descriptor.
        let handle = unsafe {
            CreateNamedPipeW(
                self.name.as_ptr(),
                open,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                256 * 1024,
                256 * 1024,
                0,
                &attributes,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Owned(handle))
    }

    /// Claims the name: a pipe of that name already there is an error.
    pub fn bind(name: &str) -> io::Result<Listener> {
        let listener = Listener { name: wide(name), descriptor: Descriptor::for_user()?, next: Mutex::new(None) };
        let first = listener.instance(true)?;
        *listener.next.lock().unwrap_or_else(|p| p.into_inner()) = Some(first);
        Ok(listener)
    }

    pub fn accept(&self) -> io::Result<Link> {
        let handle = match self.next.lock().unwrap_or_else(|p| p.into_inner()).take() {
            Some(handle) => handle,
            None => self.instance(false)?,
        };
        let event = event()?;
        // SAFETY: an OVERLAPPED is plain data.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event.0;
        // SAFETY: waits for a client on this instance.
        if unsafe { ConnectNamedPipe(handle.0, &mut overlapped) } == 0 {
            // SAFETY: reads the thread's last error.
            match unsafe { GetLastError() } {
                ERROR_PIPE_CONNECTED => {}
                ERROR_IO_PENDING => {
                    let mut done = 0u32;
                    // SAFETY: waits for the connection to complete.
                    if unsafe { GetOverlappedResult(handle.0, &overlapped, &mut done, 1) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                error => return Err(io::Error::from_raw_os_error(error as i32)),
            }
        }
        // The next client finds an instance waiting.
        if let Ok(next) = self.instance(false) {
            *self.next.lock().unwrap_or_else(|p| p.into_inner()) = Some(next);
        }
        link(handle)
    }
}

pub fn connect(name: &str) -> io::Result<Link> {
    let name = wide(name);
    for _ in 0..2 {
        // SAFETY: opens the pipe; SQOS keeps the server from acting as us beyond identifying us.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            return link(Owned(handle));
        }
        // SAFETY: reads the thread's last error.
        if unsafe { GetLastError() } != ERROR_PIPE_BUSY {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: waits up to 2 s for an instance.
        unsafe { WaitNamedPipeW(name.as_ptr(), 2000) };
    }
    Err(io::ErrorKind::TimedOut.into())
}

struct TcpWire(TcpStream);

impl Wire for TcpWire {
    fn close(&self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(timeout)
    }
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.0.set_write_timeout(timeout)
    }
}

fn tcp(stream: TcpStream) -> io::Result<Link> {
    stream.set_nodelay(true)?;
    Ok(Link { read: Box::new(stream.try_clone()?), write: Box::new(stream.try_clone()?), wire: Arc::new(TcpWire(stream)) })
}

/// Two ends of one connection, for an in-process holder: a loopback pair, its listener gone
/// once the one connection is made; the handshake still proves both ends.
pub fn pair() -> io::Result<(Link, Link)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let client = TcpStream::connect(listener.local_addr()?)?;
    let (server, _) = listener.accept()?;
    Ok((tcp(server)?, tcp(client)?))
}

/// Makes `dir` the user's alone (CONTRACT.md §4): refused unless the user owns it, then given a
/// protected access list that lets in the user alone, which every file made in it inherits.
pub(crate) fn protect_dir(dir: &std::path::Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, EqualSid, GetSecurityDescriptorDacl, WinBuiltinAdministratorsSid, ACL,
        DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSID,
        SECURITY_MAX_SID_SIZE,
    };
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let buf = token_user()?;
    // SAFETY: the buffer holds a TOKEN_USER.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut owner: PSID = null_mut();
    let mut found: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: reads the folder's owner; the descriptor it points into is freed below.
    let read = unsafe {
        GetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut found)
    };
    if read != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(read as i32));
    }
    let found = Descriptor(found);
    // SAFETY: both SIDs are valid while their buffers live.
    if unsafe { EqualSid(owner, user.User.Sid) } == 0 {
        // What an administrator's elevated token makes (or any token of theirs with UAC off) is
        // owned by the Administrators group, its default owner, not by the user: such a folder is
        // given back to the user, the one owner a token may always name. Any other is refused.
        let mut admins = [0u64; SECURITY_MAX_SID_SIZE.div_ceil(8) as usize];
        let mut size = SECURITY_MAX_SID_SIZE;
        // SAFETY: writes the well-known SID into a buffer of the size it says.
        let made = unsafe { CreateWellKnownSid(WinBuiltinAdministratorsSid, null_mut(), admins.as_mut_ptr().cast(), &mut size) };
        // SAFETY: both SIDs are valid while their buffers live.
        let administrators = made != 0 && unsafe { EqualSid(owner, admins.as_mut_ptr().cast()) } != 0;
        // SAFETY: sets the folder's owner to the user's own SID.
        if !administrators
            || unsafe {
                SetNamedSecurityInfoW(path.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, user.User.Sid, null_mut(), null(), null())
            } != ERROR_SUCCESS
        {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the holders' folder isn't the user's own"));
        }
    }
    drop(found);
    let wanted = Descriptor::from_sddl(&format!("D:P(A;OICI;FA;;;{})", user_sid()?))?;
    let (mut present, mut defaulted) = (0, 0);
    let mut dacl: *mut ACL = null_mut();
    // SAFETY: reads the access list out of our own descriptor, which outlives its use.
    if unsafe { GetSecurityDescriptorDacl(wanted.0, &mut present, &mut dacl, &mut defaulted) } == 0 || present == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: sets the folder's access list, protected from its parent's.
    let set = unsafe {
        SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        )
    };
    if set != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(set as i32));
    }
    Ok(())
}
