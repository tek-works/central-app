//! A pipe's name can be taken by anyone on the computer, so before `hello` and
//! the token are sent, the pipe's owner must be this user or SYSTEM. The owner
//! cannot be forged: naming another user as owner takes restore rights.
//!
//! The token's default owner is deliberately not accepted: for an elevated
//! process it is the Administrators group. Engines set the owner to the user
//! (docs/engine-contract.md).

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY,
    TOKEN_USER, TokenUser, WinLocalSystemSid,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_TERMINATE, TerminateProcess,
};

/// This process's `TOKEN_USER` and the SID it points to, kept together and
/// aligned.
struct Me(Vec<u64>);

impl Me {
    fn read() -> io::Result<Self> {
        let mut token: HANDLE = null_mut();
        // SAFETY: the pseudo handle of this process; `token` is ours to fill.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a handle just opened, owned by nothing else.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut buffer = vec![0u64; 64];
        let mut used = 0;
        // SAFETY: the length given is the buffer's, in bytes.
        let read = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * size_of::<u64>()) as u32,
                &mut used,
            )
        };
        if read == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(Self(buffer))
    }

    fn sid(&self) -> PSID {
        // SAFETY: the buffer was filled with a TOKEN_USER by `read`.
        unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
    }
}

/// The process that made the pipe, as the system knows it.
pub fn server_pid(pipe: RawHandle) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: an open pipe handle; `pid` is ours to fill.
    let ok = unsafe { GetNamedPipeServerProcessId(pipe, &mut pid) } != 0;
    (ok && pid != 0).then_some(pid)
}

/// End an engine that will not stop. Fails quietly for what is not ours.
pub fn terminate(pid: u32) {
    // SAFETY: a failed open gives a null handle, which is not used.
    let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if process.is_null() {
        return;
    }
    // SAFETY: a handle just opened, owned by nothing else.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    // SAFETY: opened with the right to do this.
    unsafe { TerminateProcess(process.as_raw_handle(), 1) };
}

/// Refuse a pipe somebody else made, or whose owner cannot be told.
pub fn verify_owner(pipe: RawHandle) -> io::Result<()> {
    let me = Me::read()?;
    let mut owner: PSID = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: an open handle; `owner` points into `descriptor`, freed below.
    let code = unsafe {
        GetSecurityInfo(
            pipe,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    // SAFETY: both SIDs are valid until `descriptor` and `me` go.
    let trusted = unsafe {
        let trusted = !owner.is_null()
            && (EqualSid(owner, me.sid()) != 0 || IsWellKnownSid(owner, WinLocalSystemSid) != 0);
        LocalFree(descriptor);
        trusted
    };

    trusted.then_some(()).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the engine's pipe belongs to another user",
        )
    })
}
