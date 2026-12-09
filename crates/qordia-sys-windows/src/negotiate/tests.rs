//! A real sign-in of the logged-on user, against Windows acting as the server on the same computer.

use windows_sys::Win32::Security::Authentication::Identity::{
    ASC_REQ_ALLOCATE_MEMORY, ASC_REQ_CONNECTION, AcceptSecurityContext, SECPKG_CRED_INBOUND,
};

use super::*;

/// The server's side, which only a test needs.
struct Server(Handles);

impl Server {
    fn new() -> Self {
        let name = wide("NTLM").unwrap();
        Self(Handles::acquire(&name, SECPKG_CRED_INBOUND).unwrap())
    }

    /// Takes the client's `given` token, and answers with its status and its own token.
    #[allow(unsafe_code)]
    fn accept(&mut self, given: &[u8]) -> (i32, Vec<u8>) {
        let mut input_buffer = token(Some(given));
        let input = list(&mut input_buffer);
        let mut output_buffer = token(None);
        let mut output = list(&mut output_buffer);
        let mut next = self.0.context.unwrap_or(UNSET);
        let context = self.0.context.as_ref().map_or(ptr::null(), ptr::from_ref);
        let mut attributes = 0;
        // SAFETY: as in `Negotiate::initialize`, for the server's side.
        let status = unsafe {
            AcceptSecurityContext(
                &raw const self.0.credentials,
                context,
                &raw const input,
                ASC_REQ_ALLOCATE_MEMORY | ASC_REQ_CONNECTION,
                SECURITY_NATIVE_DREP,
                &raw mut next,
                &raw mut output,
                &raw mut attributes,
                ptr::null_mut(),
            )
        };
        self.0.context = Some(next);
        (status, copy_and_free(&output_buffer))
    }
}

#[test]
fn the_logged_on_user_signs_in_with_ntlm_in_two_round_trips() {
    let mut client = Negotiate::new(Package::Ntlm, "HTTP/localhost").unwrap();
    let mut server = Server::new();
    let negotiate = client.step(None).unwrap();
    let (status, challenge) = server.accept(&negotiate);
    assert_eq!(status, SEC_I_CONTINUE_NEEDED);
    let authenticate = client.step(Some(&challenge)).unwrap();
    let (status, _) = server.accept(&authenticate);
    assert_eq!(status, SEC_E_OK);
    assert!(
        client.step(Some(&challenge)).is_err(),
        "nothing comes after done"
    );
}

#[test]
fn a_challenge_windows_cannot_read_is_an_error() {
    let mut client = Negotiate::new(Package::Ntlm, "HTTP/localhost").unwrap();
    client.step(None).unwrap();
    assert!(client.step(Some(b"not a challenge")).is_err());
}

#[test]
fn a_target_with_a_nul_is_refused() {
    let error = Negotiate::new(Package::Negotiate, "HTTP/a\0b").unwrap_err();
    assert_eq!(error.call, "InitializeSecurityContextW");
}
