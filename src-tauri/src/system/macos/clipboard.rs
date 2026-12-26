//! A private clipboard for secrets.

use std::sync::Mutex;

use objc2::rc::Retained;
use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardTypeString};
use objc2_foundation::NSString;

use crate::error::{Error, Result};
use crate::system::{CopyId, is_test};

/// The clipboard's change count right after our last copy.
static OURS: Mutex<Option<CopyId>> = Mutex::new(None);

fn clipboard() -> Retained<NSPasteboard> {
    if is_test() {
        return NSPasteboard::pasteboardWithName(&NSString::from_str("env-manager-test"));
    }
    NSPasteboard::generalPasteboard()
}

/// Copies a secret. It stays on this Mac, and clipboard managers are asked not to keep it.
/// Returns the copy's number, to clear it with later.
pub fn copy_secret(value: &str) -> Result<CopyId> {
    let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
    let count = write_secret(&clipboard(), value)?;
    *ours = Some(count);
    Ok(count)
}

/// Clears one copy, or the last one with `None`, unless something else was copied since.
pub fn clear_copied_secret(copy: Option<CopyId>) {
    let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(count) = *ours
        && copy.is_none_or(|copy| copy == count)
    {
        clear_if_unchanged(&clipboard(), count);
        *ours = None;
    }
}

fn write_secret(clipboard: &NSPasteboard, value: &str) -> Result<CopyId> {
    clipboard.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    let concealed = NSString::from_str("org.nspasteboard.ConcealedType");
    let written = clipboard.setString_forType(&NSString::from_str(value), unsafe {
        NSPasteboardTypeString
    }) && clipboard.setString_forType(&NSString::new(), &concealed);
    if !written {
        return Err(Error::Clipboard);
    }
    Ok(clipboard.changeCount())
}

fn clear_if_unchanged(clipboard: &NSPasteboard, count: CopyId) {
    if clipboard.changeCount() == count {
        clipboard.clearContents();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(clipboard: &NSPasteboard) -> Option<String> {
        let text = clipboard.stringForType(unsafe { NSPasteboardTypeString });
        text.map(|t| t.to_string())
    }

    #[test]
    fn clears_a_secret_but_never_someone_elses_copy() {
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let count = write_secret(&clipboard, "s3cret ☕").unwrap();
        assert_eq!(text(&clipboard).as_deref(), Some("s3cret ☕"));
        let types = clipboard.types().unwrap();
        assert!(types.iter().any(|t| t.to_string().contains("Concealed")));

        clear_if_unchanged(&clipboard, count);
        assert_eq!(text(&clipboard), None);

        let count = write_secret(&clipboard, "s3cret").unwrap();
        clipboard.clearContents();
        clipboard.setString_forType(&NSString::from_str("mine"), unsafe {
            NSPasteboardTypeString
        });
        clear_if_unchanged(&clipboard, count);
        assert_eq!(text(&clipboard).as_deref(), Some("mine"));
        clipboard.clearContents();
    }
}
