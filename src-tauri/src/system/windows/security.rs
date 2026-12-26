//! Files and pipes that only the user can open.

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;

use windows::Win32::Foundation::{CloseHandle, GENERIC_WRITE, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetSecurityInfo,
};
use windows::Win32::Security::{
    ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER, TokenUser,
};
use windows::Win32::Storage::FileSystem::{GetVolumeInformationByHandleW, WRITE_DAC};
use windows::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PWSTR, Result};

use super::to_io;

/// The unique name of the account that a token stands for, like `S-1-5-21-…-1001`.
pub fn account(token: HANDLE) -> Result<String> {
    let mut size = 0;
    // The first call only tells how much room it needs, as an error.
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut size) };
    let mut buffer = vec![0u64; (size as usize).div_ceil(size_of::<u64>())];
    let mut text = PWSTR::null();
    unsafe {
        let space = buffer.as_mut_ptr().cast::<c_void>();
        GetTokenInformation(token, TokenUser, Some(space), size, &mut size)?;
        let user = &*space.cast::<TOKEN_USER>();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let account = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(account?)
    }
}

pub fn own_account() -> Result<String> {
    let mut token = HANDLE::default();
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let account = account(token);
        let _ = CloseHandle(token);
        account
    }
}

/// Rules that let in the user and the system itself, which backups and virus scanners run as.
pub struct OnlyMe(PSECURITY_DESCRIPTOR);

// SAFETY: nothing changes the rules after they are made.
unsafe impl Send for OnlyMe {}

impl OnlyMe {
    pub fn new() -> Result<Self> {
        // `P` keeps out what the folder around it would allow. `FA` is full access.
        let rules = format!("D:P(A;;FA;;;{})(A;;FA;;;SY)", own_account()?);
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(rules),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )?;
        }
        Ok(OnlyMe(descriptor))
    }

    /// Only usable as long as `self` lives.
    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }

    fn apply_to(&self, file: &File) -> Result<()> {
        let handle = HANDLE(file.as_raw_handle());
        let mut features = 0;
        unsafe {
            GetVolumeInformationByHandleW(handle, None, None, None, Some(&mut features), None)?
        };
        if features & FILE_PERSISTENT_ACLS == 0 {
            // A USB stick, usually. It has no way to keep anyone out.
            return Ok(());
        }
        let (mut present, mut defaulted) = (false.into(), false.into());
        let mut list: *mut ACL = null_mut();
        unsafe {
            GetSecurityDescriptorDacl(self.0, &mut present, &mut list, &mut defaulted)?;
            let what = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
            SetSecurityInfo(handle, SE_FILE_OBJECT, what, None, None, Some(list), None).ok()
        }
    }
}

impl Drop for OnlyMe {
    fn drop(&mut self) {
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// An empty file that only the user can read. With `replace` it may take the place of an older one,
/// and without it that fails, even for a broken link.
pub fn create_private(path: &Path, replace: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .write(true)
        .access_mode(GENERIC_WRITE.0 | WRITE_DAC.0);
    // Nobody else can open it until it is closed, so nobody gets in before the rules are set.
    options.share_mode(0);
    match replace {
        true => options.create(true).truncate(true),
        false => options.create_new(true),
    };
    let file = options.open(path)?;
    if let Err(e) = OnlyMe::new().and_then(|rules| rules.apply_to(&file)) {
        drop(file);
        if !replace {
            let _ = fs::remove_file(path);
        }
        return Err(to_io(e));
    }
    Ok(file)
}

/// The data folder is inside the user's profile, which already keeps other users out.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::Command;

    fn rules(path: &Path) -> String {
        let output = Command::new("icacls").arg(path).output().unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[test]
    fn only_the_user_can_read_private_files() {
        let dir = tempfile::tempdir().unwrap();
        let everyone = Command::new("icacls")
            .arg(dir.path())
            .args(["/grant", "*S-1-1-0:(OI)(CI)R"])
            .output();
        assert!(everyone.unwrap().status.success());
        let path = dir.path().join("export.json");
        fs::write(&path, "older and longer").unwrap();
        // One rule per line, and `(I)` marks the ones from the folder.
        assert!(rules(&path).contains("(I)"));

        let mut file = create_private(&path, true).unwrap();
        file.write_all(b"new").unwrap();
        assert!(File::open(&path).is_err());
        drop(file);
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let private = rules(&path);
        assert_eq!(private.matches(":(F)").count(), 2, "{private}");
        assert!(
            !private.contains("(I)") && !private.contains("(R)"),
            "{private}"
        );

        assert!(create_private(&path, false).is_err());
        let fresh = dir.path().join(".env");
        create_private(&fresh, false).unwrap();
        assert!(!rules(&fresh).contains("(I)"));
    }
}
