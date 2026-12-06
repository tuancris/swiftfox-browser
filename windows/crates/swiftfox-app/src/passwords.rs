//! Local password manager for Windows.
//!
//! * The vault is encrypted with DPAPI (bound to the signed-in Windows user) and
//!   stored in `%LOCALAPPDATA%\SwiftFox\passwords.vault`. Nothing is uploaded.
//! * Showing or copying a password on `swiftfox://passwords` asks Windows to
//!   confirm it is you with Windows Hello or your Windows account password.

use crate::browser::UserEvent;
use swiftfox_storage::passwords::VaultFile;
use tao::event_loop::EventLoopProxy;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL, HWND};

const ENTROPY: &[u8] = b"SwiftFox saved passwords v1";

pub fn vault() -> VaultFile {
    VaultFile::open(protect, unprotect)
}

fn protect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi(data, true)
}

fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi(data, false)
}

fn dpapi(data: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let result = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                w!("SwiftFox passwords"),
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                Some(&entropy),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    result.ok()?;
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe {
        let _ = LocalFree(HLOCAL(output.pbData.cast()));
    }
    Some(bytes)
}

/// Answer from the "Save password?" prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    Save,
    Never,
    NotNow,
}

const SAVE_BUTTON: i32 = 100;
const NEVER_BUTTON: i32 = 101;
const NOT_NOW_BUTTON: i32 = 102;

/// Ask whether to save (or update) a password. Uses a Task Dialog with clear
/// buttons; falls back to a Yes/No/Cancel message box if comctl32 v6 is missing.
pub fn ask_to_save(owner: HWND, host: &str, username: &str, update: bool) -> SaveChoice {
    let who = if username.is_empty() {
        "this site".to_owned()
    } else {
        format!("\u{201C}{username}\u{201D}")
    };
    let title = if update {
        format!("Update saved password for {host}?")
    } else {
        format!("Save password for {host}?")
    };
    let content = format!(
        "SwiftFox can remember the password for {who} so you can sign in faster next time.\n\n\
         It is encrypted with your Windows account and stays on this PC. Nothing is uploaded."
    );
    if let Some(choice) = task_dialog(owner, &title, &content, update) {
        return choice;
    }
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDNO, IDYES, MB_ICONQUESTION, MB_YESNO, MB_YESNOCANCEL,
    };
    let text = if update {
        format!("{title}\n\n{content}")
    } else {
        format!("{title}\n\n{content}\n\nYes = Save, No = Never for this site, Cancel = Not now")
    };
    let style = if update {
        MB_YESNO | MB_ICONQUESTION
    } else {
        MB_YESNOCANCEL | MB_ICONQUESTION
    };
    match unsafe { MessageBoxW(owner, &HSTRING::from(text), w!("SwiftFox"), style) } {
        IDYES => SaveChoice::Save,
        IDNO if !update => SaveChoice::Never,
        _ => SaveChoice::NotNow,
    }
}

fn task_dialog(owner: HWND, title: &str, content: &str, update: bool) -> Option<SaveChoice> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Controls::{
        TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
        TDF_POSITION_RELATIVE_TO_WINDOW,
    };
    type TaskDialogIndirect = unsafe extern "system" fn(
        *const TASKDIALOGCONFIG,
        *mut i32,
        *mut i32,
        *mut windows::Win32::Foundation::BOOL,
    ) -> windows::core::HRESULT;

    // Resolved at run time so binaries without the Common Controls v6 manifest
    // (unit-test executables) still load.
    let function = unsafe {
        let module = LoadLibraryW(w!("comctl32.dll")).ok()?;
        GetProcAddress(module, windows::core::s!("TaskDialogIndirect"))?
    };
    let function: TaskDialogIndirect = unsafe { std::mem::transmute(function) };
    let title = HSTRING::from(title);
    let content = HSTRING::from(content);
    let save = HSTRING::from(if update { "Update" } else { "Save" });
    let never = HSTRING::from("Never for this site");
    let not_now = HSTRING::from("Not now");
    let mut buttons = vec![TASKDIALOG_BUTTON {
        nButtonID: SAVE_BUTTON,
        pszButtonText: PCWSTR(save.as_ptr()),
    }];
    if !update {
        buttons.push(TASKDIALOG_BUTTON {
            nButtonID: NEVER_BUTTON,
            pszButtonText: PCWSTR(never.as_ptr()),
        });
    }
    buttons.push(TASKDIALOG_BUTTON {
        nButtonID: NOT_NOW_BUTTON,
        pszButtonText: PCWSTR(not_now.as_ptr()),
    });
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        hwndParent: owner,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW,
        pszWindowTitle: w!("SwiftFox"),
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: SAVE_BUTTON,
        ..Default::default()
    };
    let mut pressed = 0;
    let result = unsafe {
        function(
            &config,
            &mut pressed,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if result.is_err() {
        return None;
    }
    Some(match pressed {
        SAVE_BUTTON => SaveChoice::Save,
        NEVER_BUTTON => SaveChoice::Never,
        _ => SaveChoice::NotNow,
    })
}

/// Result of asking Windows to confirm the user's identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verification {
    Verified,
    Failed,
    /// Windows Hello is unavailable or has not been set up.
    Unavailable,
}

/// Start Windows Hello verification. The answer arrives as `UserEvent::UserVerified`.
/// Returns false if Windows Hello could not even be started.
pub fn start_windows_hello(owner: HWND, proxy: EventLoopProxy<UserEvent>) -> bool {
    use windows::Foundation::{AsyncOperationCompletedHandler, AsyncStatus, IAsyncOperation};
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;

    let started = (|| -> windows::core::Result<()> {
        let interop = windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let operation: IAsyncOperation<UserConsentVerificationResult> = unsafe {
            interop.RequestVerificationForWindowAsync(
                owner,
                &HSTRING::from("SwiftFox wants to show a saved password."),
            )?
        };
        operation.SetCompleted(&AsyncOperationCompletedHandler::new(
            move |operation: Option<&IAsyncOperation<UserConsentVerificationResult>>,
                  status: AsyncStatus| {
                let result = if status == AsyncStatus::Completed {
                    operation.and_then(|op| op.GetResults().ok())
                } else {
                    None
                };
                let verification = match result {
                    Some(UserConsentVerificationResult::Verified) => Verification::Verified,
                    Some(
                        UserConsentVerificationResult::DeviceNotPresent
                        | UserConsentVerificationResult::NotConfiguredForUser
                        | UserConsentVerificationResult::DisabledByPolicy,
                    ) => Verification::Unavailable,
                    _ => Verification::Failed,
                };
                let _ = proxy.send_event(UserEvent::UserVerified(verification));
                Ok(())
            },
        ))
    })();
    started.is_ok()
}

/// Older Windows versions and accounts without Hello can reauthenticate with
/// the current Windows account password. A different valid account is rejected.
pub fn verify_account(owner: HWND) -> bool {
    use windows::core::PWSTR;
    use windows::Win32::Security::Credentials::{
        CredUIPromptForWindowsCredentialsW, CredUnPackAuthenticationBufferW,
        CREDUIWIN_ENUMERATE_CURRENT_USER, CREDUI_INFOW, CRED_PACK_PROTECTED_CREDENTIALS,
    };
    use windows::Win32::System::Com::CoTaskMemFree;

    let info = CREDUI_INFOW {
        cbSize: std::mem::size_of::<CREDUI_INFOW>() as u32,
        hwndParent: owner,
        pszMessageText: w!(
            "Confirm your Windows account password to access a SwiftFox saved password."
        ),
        pszCaptionText: w!("SwiftFox"),
        ..Default::default()
    };
    let mut package = 0;
    let mut buffer = std::ptr::null_mut();
    let mut buffer_size = 0;
    let mut username = [0u16; 513];
    let mut domain = [0u16; 338];
    let mut password = [0u16; 513];
    let mut user_len = username.len() as u32;
    let mut domain_len = domain.len() as u32;
    let mut password_len = password.len() as u32;

    unsafe {
        let response = CredUIPromptForWindowsCredentialsW(
            Some(&info),
            0,
            &mut package,
            None,
            0,
            &mut buffer,
            &mut buffer_size,
            None,
            CREDUIWIN_ENUMERATE_CURRENT_USER,
        );
        if buffer.is_null() {
            return false;
        }
        let unpacked = response == 0
            && CredUnPackAuthenticationBufferW(
                CRED_PACK_PROTECTED_CREDENTIALS,
                buffer,
                buffer_size,
                PWSTR(username.as_mut_ptr()),
                &mut user_len,
                PWSTR(domain.as_mut_ptr()),
                Some(&mut domain_len),
                PWSTR(password.as_mut_ptr()),
                &mut password_len,
            )
            .is_ok();
        for index in 0..buffer_size as usize {
            buffer.cast::<u8>().add(index).write_volatile(0);
        }
        CoTaskMemFree(Some(buffer));

        let verified = unpacked
            && verify_current_user(
                PCWSTR(username.as_ptr()),
                if domain[0] == 0 {
                    PCWSTR::null()
                } else {
                    PCWSTR(domain.as_ptr())
                },
                PCWSTR(password.as_ptr()),
            );
        for character in &mut password {
            std::ptr::write_volatile(character, 0);
        }
        verified
    }
}

fn verify_current_user(username: PCWSTR, domain: PCWSTR, password: PCWSTR) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Security::{
        EqualSid, GetTokenInformation, LogonUserW, TokenUser, LOGON32_LOGON_INTERACTIVE,
        LOGON32_PROVIDER_DEFAULT, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn token_user(token: HANDLE) -> Option<Vec<usize>> {
        let mut size = 0;
        unsafe {
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
            if size < std::mem::size_of::<TOKEN_USER>() as u32 {
                return None;
            }
            let mut data = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
            GetTokenInformation(
                token,
                TokenUser,
                Some(data.as_mut_ptr().cast()),
                size,
                &mut size,
            )
            .ok()?;
            Some(data)
        }
    }

    unsafe {
        let mut current = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut current).is_err() {
            return false;
        }
        let mut entered = HANDLE::default();
        let verified = if LogonUserW(
            username,
            domain,
            password,
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut entered,
        )
        .is_ok()
        {
            let verified =
                token_user(current)
                    .zip(token_user(entered))
                    .is_some_and(|(current, entered)| {
                        let current = &*current.as_ptr().cast::<TOKEN_USER>();
                        let entered = &*entered.as_ptr().cast::<TOKEN_USER>();
                        EqualSid(current.User.Sid, entered.User.Sid).is_ok()
                    });
            let _ = CloseHandle(entered);
            verified
        } else {
            false
        };
        let _ = CloseHandle(current);
        verified
    }
}

/// Put a password on the clipboard, flagged so Windows clipboard history and
/// cloud clipboard skip it.
pub fn copy_to_clipboard(owner: HWND, text: &str) -> bool {
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(owner).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                let _ = GlobalUnlock(memory);
                if SetClipboardData(CF_UNICODETEXT, HANDLE(memory.0)).is_ok() {
                    ok = true;
                    for format in [
                        w!("ExcludeClipboardContentFromMonitorProcessing"),
                        w!("CanIncludeInClipboardHistory"),
                        w!("CanUploadToCloudClipboard"),
                    ] {
                        let id = RegisterClipboardFormatW(format);
                        if let Ok(zero) = GlobalAlloc(GMEM_MOVEABLE, 4) {
                            let value = GlobalLock(zero).cast::<u32>();
                            if !value.is_null() {
                                *value = 0;
                                let _ = GlobalUnlock(zero);
                            }
                            if SetClipboardData(id, HANDLE(zero.0)).is_err() {
                                let _ = GlobalFree(zero);
                            }
                        }
                    }
                }
            }
            if !ok {
                let _ = GlobalFree(memory);
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// True if the user pressed a key or clicked within `ms` milliseconds and this
/// window is in front. Pages cannot fake this, so a script cannot silently
/// harvest saved passwords by focusing a field on its own.
pub fn recent_user_input(window: HWND, ms: u32) -> bool {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetForegroundWindow, GA_ROOT};

    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        let front = GetForegroundWindow();
        if front != window && GetAncestor(front, GA_ROOT) != window {
            return false;
        }
        GetLastInputInfo(&mut info).as_bool() && GetTickCount().wrapping_sub(info.dwTime) <= ms
    }
}

/// Native menu listing saved usernames at the mouse pointer. Returns the index chosen.
pub fn choose_account(owner: HWND, host: &str, usernames: &[String]) -> Option<usize> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, TrackPopupMenuEx, MF_GRAYED,
        MF_SEPARATOR, MF_STRING, TPM_RETURNCMD, TPM_TOPALIGN,
    };
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            &HSTRING::from(format!("Fill saved password for {host}")),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        for (index, name) in usernames.iter().enumerate() {
            let label = if name.is_empty() {
                "(no username)"
            } else {
                name
            };
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                index + 1,
                &HSTRING::from(label.replace('&', "&&")),
            );
        }
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let chosen = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_TOPALIGN).0,
            point.x,
            point.y + 12,
            owner,
            None,
        );
        let _ = DestroyMenu(menu);
        (chosen.0 as usize).checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trips_in_the_current_windows_account() {
        let plain = b"SwiftFox test fixture";
        let encrypted = protect(plain).expect("encrypt fixture with DPAPI");
        assert!(!encrypted.windows(plain.len()).any(|bytes| bytes == plain));
        assert_eq!(unprotect(&encrypted).as_deref(), Some(plain.as_slice()));
    }
}
