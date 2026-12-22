// the computer's own file pickers and clipboard, a phone build has no pickers yet so asking there just finds nothing, and the iphone's clipboard is uikit's pasteboard

use std::path::PathBuf;

// a phone, where there's no window to drag, resize or put in fullscreen
pub(crate) const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

// a file to open, from the system's picker
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) async fn pick_file(title: &str, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new().set_title(crate::i18n::tr(title.into()).as_ref()).add_filter(crate::i18n::tr(kind.into()).as_ref(), extensions).pick_file().await.map(|f| f.path().to_path_buf())
}

// multiple files to open in-place without copying
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) async fn pick_files(title: &str, kind: &str, extensions: &[&str]) -> Vec<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title(crate::i18n::tr(title.into()).as_ref())
        .add_filter(crate::i18n::tr(kind.into()).as_ref(), extensions)
        .pick_files()
        .await
        .map(|list| list.into_iter().map(|f| f.path().to_path_buf()).collect())
        .unwrap_or_default()
}

// the same, for code already off the main thread that can wait on the picker
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn pick_file_now(title: &str, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(crate::i18n::tr(title.into()).as_ref()).add_filter(crate::i18n::tr(kind.into()).as_ref(), extensions).pick_file()
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) async fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new().set_title(crate::i18n::tr(title.into()).as_ref()).pick_folder().await.map(|f| f.path().to_path_buf())
}

// where to save a new file, suggesting a name
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) async fn save_file(title: &str, name: &str, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new().set_title(crate::i18n::tr(title.into()).as_ref()).set_file_name(name).add_filter(crate::i18n::tr(kind.into()).as_ref(), extensions).save_file().await.map(|f| f.path().to_path_buf())
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn copy_text(text: String) -> bool {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok()
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub(crate) fn paste_text() -> Option<String> {
    arboard::Clipboard::new().and_then(|mut c| c.get_text()).ok()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) async fn pick_file(_title: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) async fn pick_files(_title: &str, _kind: &str, _extensions: &[&str]) -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn pick_file_now(_title: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) async fn pick_folder(_title: &str) -> Option<PathBuf> {
    None
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) async fn save_file(_title: &str, _name: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "android")]
pub(crate) fn copy_text(_text: String) -> bool {
    false
}

#[cfg(target_os = "android")]
pub(crate) fn paste_text() -> Option<String> {
    None
}

#[cfg(target_os = "ios")]
pub(crate) fn copy_text(text: String) -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    // uikit is already linked by winit, so the pasteboard is looked up by name instead of pulling in another crate
    let board: Option<Retained<AnyObject>> = unsafe { msg_send![class!(UIPasteboard), generalPasteboard] };
    let Some(board) = board else { return false };
    let words = NSString::from_str(&text);
    let _: () = unsafe { msg_send![&*board, setString: &*words] };
    true
}

#[cfg(target_os = "ios")]
pub(crate) fn paste_text() -> Option<String> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    let board: Option<Retained<AnyObject>> = unsafe { msg_send![class!(UIPasteboard), generalPasteboard] };
    let board = board?;
    let words: Option<Retained<NSString>> = unsafe { msg_send![&*board, string] };
    words.map(|w| w.to_string())
}
