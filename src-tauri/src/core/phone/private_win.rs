//! Windows: the files of the phone door made for the user and the system alone (`store.rs`), as
//! `0600` makes them on macOS and Linux.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::CreateFileW;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// A handle of ours, closed once.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// A security descriptor out of its text, freed with it.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the system allocated it for us with `LocalAlloc`.
        unsafe { LocalFree(self.0) };
    }
}

impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Descriptor> {
        let sddl: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: parses our text into a descriptor freed on drop.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Descriptor(descriptor))
    }
}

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
fn user_sid() -> io::Result<String> {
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

/// A new file at `path`, open for writing, that only the user and the system may read or write,
/// from the moment it is there: its access list is given as it is made and takes nothing from its
/// folder's. A path that is there already is an error, and so is a disk that keeps no access lists.
pub(super) fn create_private(path: &std::path::Path) -> io::Result<std::fs::File> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationByHandleW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL};
    use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // The owner is named too: what an administrator's elevated token makes would be the
    // Administrators group's, whose members could then change the list.
    let sid = user_sid()?;
    let descriptor = Descriptor::from_sddl(&format!("O:{sid}D:P(A;;FA;;;{sid})(A;;FA;;;SY)"))?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    // SAFETY: a NUL-terminated path and a descriptor that outlive the call.
    let handle = unsafe { CreateFileW(wide.as_ptr(), GENERIC_WRITE, 0, &attributes, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, null_mut()) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh handle that nothing else owns.
    let file = unsafe { std::fs::File::from_raw_handle(handle) };
    let mut flags = 0u32;
    // SAFETY: asks an open file's volume for its flags alone.
    let read = unsafe { GetVolumeInformationByHandleW(file.as_raw_handle(), null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0) };
    if read == 0 || flags & FILE_PERSISTENT_ACLS == 0 {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(io::Error::new(io::ErrorKind::Unsupported, "this disk keeps no access lists"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// The access list of the file at `path`, as SDDL.
    fn list_of(path: &std::path::Path) -> String {
        use windows_sys::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut found: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: reads the file's access list; the descriptor is freed on drop.
        assert_eq!(unsafe { GetNamedSecurityInfoW(wide.as_ptr(), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), null_mut(), &mut found) }, 0);
        let found = Descriptor(found);
        let mut text: *mut u16 = null_mut();
        // SAFETY: writes the list as text, freed below.
        assert_ne!(unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(found.0, SDDL_REVISION_1, DACL_SECURITY_INFORMATION, &mut text, null_mut()) }, 0);
        // SAFETY: a NUL-terminated wide string from the call above.
        unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            let list = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast());
            list
        }
    }

    /// The phone door's key is written so: the user and the system are let in, no one else and
    /// nothing from the folder, still so once the file took another's place.
    #[test]
    fn a_private_file_lets_in_the_user_and_the_system_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (new, place) = (dir.path().join("key.tmp"), dir.path().join("key.json"));
        std::fs::write(&place, b"old").unwrap();
        let mut file = create_private(&new).unwrap();
        file.write_all(b"key").unwrap();
        drop(file);
        assert!(create_private(&new).is_err(), "a file that was there was taken");
        std::fs::rename(&new, &place).unwrap();
        assert_eq!(std::fs::read(&place).unwrap(), b"key");
        let list = list_of(&place);
        assert!(list.starts_with("D:P"), "{list}");
        assert_eq!(list.matches("(A;").count(), 2, "{list}");
        assert_eq!(list.matches('(').count(), 2, "{list}");
        assert!(list.contains(";;;SY)"), "{list}");
    }
}
