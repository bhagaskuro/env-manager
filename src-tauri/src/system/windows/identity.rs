//! Makes sure who is there: Windows Hello, or the Windows password on a PC without it.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use windows::Security::Credentials::UI::{
    UserConsentVerificationResult as Answer, UserConsentVerifier,
    UserConsentVerifierAvailability as Availability,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCOUNT_RESTRICTION, ERROR_CANCELLED, ERROR_LOGON_FAILURE, ERROR_SUCCESS,
    HANDLE, HWND, WIN32_ERROR,
};
use windows::Win32::Security::Credentials::{
    CRED_PACK_PROTECTED_CREDENTIALS, CREDUI_INFOW, CREDUIWIN_ENUMERATE_CURRENT_USER,
    CredUIPromptForWindowsCredentialsW, CredUnPackAuthenticationBufferW,
};
use windows::Win32::Security::{LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LogonUserW};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result as WinResult, factory, w};
use windows_future::IAsyncOperation;
use zeroize::{Zeroize, Zeroizing};

use super::security::{account, own_account};
use crate::error::{Error, Result};

const TRIES: usize = 3;

pub fn confirm_identity(app: &AppHandle, reason: &str) -> Result<bool> {
    let window = app.get_webview_window("main");
    let owner = window.as_ref().and_then(|w| w.hwnd().ok());
    let owner = owner.unwrap_or_default();
    if window.is_none_or(|w| !w.is_visible().unwrap_or(false)) {
        // Asked for by a notification or an editor, while this app has no window in sight.
        thread::spawn(bring_question_forward);
    }
    // Without an answer from Windows Hello, for any reason, the password decides.
    match hello(owner, reason) {
        Ok(Some(answer)) => Ok(answer),
        Ok(None) | Err(_) => password(owner, reason).map_err(|e| Error::Identity(e.message())),
    }
}

/// `None` when this PC has no Windows Hello, or it can't be used right now.
fn hello(owner: HWND, reason: &str) -> WinResult<Option<bool>> {
    if UserConsentVerifier::CheckAvailabilityAsync()?.join()? != Availability::Available {
        return Ok(None);
    }
    let message = HSTRING::from(format!("Environment Manager wants to {reason}."));
    let verifier = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    let asking: IAsyncOperation<Answer> =
        unsafe { verifier.RequestVerificationForWindowAsync(owner, &message)? };
    Ok(match asking.join()? {
        Answer::Verified => Some(true),
        Answer::Canceled | Answer::RetriesExhausted => Some(false),
        _ => None,
    })
}

/// Windows puts the question behind other windows when the app that asks isn't in front.
fn bring_question_forward() {
    for _ in 0..25 {
        thread::sleep(Duration::from_millis(200));
        let question = unsafe { FindWindowW(w!("Credential Dialog Xaml Host"), None) };
        if let Ok(question) = question {
            let _ = unsafe { SetForegroundWindow(question) };
            return;
        }
    }
}

fn password(owner: HWND, reason: &str) -> WinResult<bool> {
    let title = HSTRING::from("Environment Manager");
    let message = HSTRING::from(format!("Enter your Windows password to {reason}."));
    let info = CREDUI_INFOW {
        cbSize: size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner,
        pszMessageText: PCWSTR(message.as_ptr()),
        pszCaptionText: PCWSTR(title.as_ptr()),
        ..Default::default()
    };
    // Shown above the password field from the second time on.
    let mut problem = ERROR_SUCCESS;
    for _ in 0..TRIES {
        let mut kind = 0;
        let mut answer = Typed::default();
        let result = unsafe {
            CredUIPromptForWindowsCredentialsW(
                Some(&info),
                problem.0,
                &mut kind,
                None,
                0,
                &mut answer.data,
                &mut answer.size,
                None,
                CREDUIWIN_ENUMERATE_CURRENT_USER,
            )
        };
        match WIN32_ERROR(result) {
            ERROR_SUCCESS => {}
            ERROR_CANCELLED => return Ok(false),
            failure => return Err(failure.into()),
        }
        if answer.is_right()? {
            return Ok(true);
        }
        problem = ERROR_LOGON_FAILURE;
    }
    Ok(false)
}

/// What the person typed, packed by Windows.
struct Typed {
    data: *mut c_void,
    size: u32,
}

impl Default for Typed {
    fn default() -> Self {
        Typed {
            data: null_mut(),
            size: 0,
        }
    }
}

impl Drop for Typed {
    fn drop(&mut self) {
        if self.data.is_null() {
            return;
        }
        unsafe {
            std::slice::from_raw_parts_mut(self.data.cast::<u8>(), self.size as usize).zeroize();
            CoTaskMemFree(Some(self.data));
        }
    }
}

impl Typed {
    /// Whether it is the password of the user who runs this app. Another account's won't do.
    fn is_right(&self) -> WinResult<bool> {
        let mut name = [0u16; 514];
        let mut domain = [0u16; 338];
        let mut password = Zeroizing::new([0u16; 512]);
        let mut sizes = [name.len(), domain.len(), password.len()].map(|size| size as u32);
        let [name_size, domain_size, password_size] = &mut sizes;
        let unpacked = unsafe {
            CredUnPackAuthenticationBufferW(
                CRED_PACK_PROTECTED_CREDENTIALS,
                self.data,
                self.size,
                Some(PWSTR(name.as_mut_ptr())),
                name_size,
                Some(PWSTR(domain.as_mut_ptr())),
                Some(domain_size),
                Some(PWSTR(password.as_mut_ptr())),
                password_size,
            )
        };
        if unpacked.is_err() {
            return Ok(false);
        }
        // Windows often leaves both in the name, as `PC\user`.
        let name = text(&name);
        let (domain, name) = match name.split_once('\\') {
            Some((domain, name)) => (domain.to_string(), name.to_string()),
            None => (text(&domain), name),
        };
        let domain = HSTRING::from(domain);
        let mut token = HANDLE::default();
        let logged_on = unsafe {
            LogonUserW(
                &HSTRING::from(&name),
                match domain.is_empty() {
                    true => PCWSTR::null(),
                    false => PCWSTR(domain.as_ptr()),
                },
                PCWSTR(password.as_ptr()),
                LOGON32_LOGON_INTERACTIVE,
                LOGON32_PROVIDER_DEFAULT,
                &mut token,
            )
        };
        match logged_on {
            Ok(()) => {
                let account = account(token);
                let _ = unsafe { CloseHandle(token) };
                Ok(account? == own_account()?)
            }
            // Windows knows the account and lets nobody else use its empty password, so there is
            // nothing to check against.
            Err(e) if e.code() == ERROR_ACCOUNT_RESTRICTION.to_hresult() => {
                let own = std::env::var("USERNAME").unwrap_or_default();
                Ok(password[0] == 0 && name.eq_ignore_ascii_case(&own))
            }
            Err(_) => Ok(false),
        }
    }
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}
