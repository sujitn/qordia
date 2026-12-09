//! Signing the logged-on user in to a server, as a proxy asks with `Negotiate` or `NTLM`: Windows
//! makes each token (SSPI), so no password is ever seen or kept.

use core::ffi::c_void;
use core::{fmt, ptr};

use windows_sys::Win32::Foundation::{SEC_E_OK, SEC_I_CONTINUE_NEEDED};
use windows_sys::Win32::Security::Authentication::Identity::{
    AcquireCredentialsHandleW, DeleteSecurityContext, FreeContextBuffer, FreeCredentialsHandle,
    ISC_REQ_ALLOCATE_MEMORY, ISC_REQ_CONNECTION, InitializeSecurityContextW, SECBUFFER_TOKEN,
    SECBUFFER_VERSION, SECPKG_CRED_OUTBOUND, SECURITY_NATIVE_DREP, SecBuffer, SecBufferDesc,
};
use windows_sys::Win32::Security::Credentials::SecHandle;

use crate::error::SysError;
use crate::wide::wide;

/// How the user is signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    /// Kerberos when the server has a name in the domain, and else NTLM.
    Negotiate,
    /// NTLM only.
    Ntlm,
}

/// One sign-in of the logged-on user to one server.
pub struct Negotiate {
    handles: Handles,
    target: Vec<u16>,
    done: bool,
}

/// The credentials and the context of one side of a sign-in, freed when dropped.
struct Handles {
    credentials: SecHandle,
    context: Option<SecHandle>,
}

/// A handle not yet made.
const UNSET: SecHandle = SecHandle {
    dwLower: 0,
    dwUpper: 0,
};

impl Negotiate {
    /// A sign-in with `package` to the server named `target`, a service principal name such as
    /// `HTTP/proxy.example.com`.
    ///
    /// # Errors
    ///
    /// [`SysError`] when Windows has no credentials of the user for `package`.
    pub fn new(package: Package, target: &str) -> Result<Self, SysError> {
        const CALL: &str = "AcquireCredentialsHandleW";
        let name = match package {
            Package::Negotiate => "Negotiate",
            Package::Ntlm => "NTLM",
        };
        let name = wide(name).ok_or(SysError::nul(CALL))?;
        let target = wide(target).ok_or(SysError::nul("InitializeSecurityContextW"))?;
        let handles = Handles::acquire(&name, SECPKG_CRED_OUTBOUND);
        Ok(Self {
            handles: handles.map_err(|code| SysError { call: CALL, code })?,
            target,
            done: false,
        })
    }

    /// The token to send next: the first with no `challenge`, then one for each challenge the
    /// server sends back.
    ///
    /// # Errors
    ///
    /// [`SysError`] when Windows refuses the challenge, or the sign-in is done already.
    pub fn step(&mut self, challenge: Option<&[u8]>) -> Result<Vec<u8>, SysError> {
        const CALL: &str = "InitializeSecurityContextW";
        /// `SEC_E_INVALID_TOKEN`: a challenge after the sign-in was done.
        const INVALID_TOKEN: u32 = 0x8009_0308;
        if self.done {
            return Err(SysError {
                call: CALL,
                code: INVALID_TOKEN,
            });
        }
        let (status, token) = self.initialize(challenge);
        match status {
            SEC_I_CONTINUE_NEEDED => Ok(token),
            SEC_E_OK => {
                self.done = true;
                Ok(token)
            }
            code => Err(SysError {
                call: CALL,
                code: code.cast_unsigned(),
            }),
        }
    }

    #[allow(unsafe_code)]
    fn initialize(&mut self, challenge: Option<&[u8]>) -> (i32, Vec<u8>) {
        let mut input_buffer = token(challenge);
        let input = list(&mut input_buffer);
        let mut output_buffer = token(None);
        let mut output = list(&mut output_buffer);
        let mut next = self.handles.context.unwrap_or(UNSET);
        let mut attributes = 0;
        let context = self
            .handles
            .context
            .as_ref()
            .map_or(ptr::null(), ptr::from_ref);
        let input = if challenge.is_some() {
            &raw const input
        } else {
            ptr::null()
        };
        // SAFETY: the credentials are open; `context` is null on the first step and else the
        // context this sign-in made; the target is NUL-terminated; the input buffer, when given,
        // points into `challenge`, which outlives the call and which Windows only reads; Windows
        // allocates the output token (ISC_REQ_ALLOCATE_MEMORY), which `copy_and_free` frees.
        let status = unsafe {
            InitializeSecurityContextW(
                &raw const self.handles.credentials,
                context,
                self.target.as_ptr(),
                ISC_REQ_ALLOCATE_MEMORY | ISC_REQ_CONNECTION,
                0,
                SECURITY_NATIVE_DREP,
                input,
                0,
                &raw mut next,
                &raw mut output,
                &raw mut attributes,
                ptr::null_mut(),
            )
        };
        if status == SEC_E_OK || status == SEC_I_CONTINUE_NEEDED {
            self.handles.context = Some(next);
        }
        (status, copy_and_free(&output_buffer))
    }
}

impl fmt::Debug for Negotiate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Negotiate")
            .field("done", &self.done)
            .finish_non_exhaustive()
    }
}

impl Handles {
    /// The logged-on user's credentials for the package `name`, for the side `usage`
    /// (`SECPKG_CRED_OUTBOUND` for a client), or the error code.
    #[allow(unsafe_code)]
    fn acquire(name: &[u16], usage: u32) -> Result<Self, u32> {
        let mut credentials = UNSET;
        // SAFETY: `name` is NUL-terminated and outlives the call. A null principal and null
        // authentication data stand for the logged-on user, and `credentials` is borrowed
        // mutably for the call, which fills it.
        let status = unsafe {
            AcquireCredentialsHandleW(
                ptr::null(),
                name.as_ptr(),
                usage,
                ptr::null(),
                ptr::null(),
                None,
                ptr::null(),
                &raw mut credentials,
                ptr::null_mut(),
            )
        };
        if status != SEC_E_OK {
            return Err(status.cast_unsigned());
        }
        Ok(Self {
            credentials,
            context: None,
        })
    }
}

impl Drop for Handles {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        if let Some(context) = &self.context {
            // SAFETY: the context was made by this sign-in and is deleted once, here.
            unsafe { DeleteSecurityContext(context) };
        }
        // SAFETY: the credentials were acquired by `acquire` and are freed once, here.
        unsafe { FreeCredentialsHandle(&raw const self.credentials) };
    }
}

/// A token buffer over `bytes`, which Windows only reads, or with none, for Windows to fill.
fn token(bytes: Option<&[u8]>) -> SecBuffer {
    SecBuffer {
        cbBuffer: bytes.map_or(0, |bytes| u32::try_from(bytes.len()).unwrap_or(0)),
        BufferType: SECBUFFER_TOKEN,
        pvBuffer: bytes.map_or(ptr::null_mut(), |bytes| bytes.as_ptr().cast_mut().cast()),
    }
}

/// A list of the one `buffer`, which must stay where it is while the list is used.
fn list(buffer: &mut SecBuffer) -> SecBufferDesc {
    SecBufferDesc {
        ulVersion: SECBUFFER_VERSION,
        cBuffers: 1,
        pBuffers: buffer,
    }
}

/// The bytes of a token Windows allocated, which it then frees.
#[allow(unsafe_code)]
fn copy_and_free(buffer: &SecBuffer) -> Vec<u8> {
    if buffer.pvBuffer.is_null() {
        return Vec::new();
    }
    let length = usize::try_from(buffer.cbBuffer).unwrap_or(0);
    // SAFETY: Windows allocated `cbBuffer` bytes at `pvBuffer` for the token.
    let bytes = unsafe { core::slice::from_raw_parts(buffer.pvBuffer.cast::<u8>(), length) };
    let token = bytes.to_vec();
    // SAFETY: Windows allocated the buffer for the caller (ISC_REQ_ALLOCATE_MEMORY), and it is
    // freed once, here, after it is copied.
    unsafe { FreeContextBuffer(buffer.pvBuffer.cast::<c_void>()) };
    token
}

#[cfg(test)]
mod tests;
