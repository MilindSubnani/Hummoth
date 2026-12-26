// the computer's own file pickers and clipboard, a phone build has no pickers yet so asking there just finds nothing, and the iphone's clipboard is uikit's pasteboard

use std::path::{Path, PathBuf};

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

// an iphone picks from the files app, one screen over this one
#[cfg(target_os = "ios")]
pub(crate) async fn pick_file(_title: &str, _kind: &str, extensions: &[&str]) -> Option<PathBuf> {
    crate::ios::pick(extensions, false).await.into_iter().next()
}

#[cfg(target_os = "ios")]
pub(crate) async fn pick_files(_title: &str, _kind: &str, extensions: &[&str]) -> Vec<PathBuf> {
    crate::ios::pick(extensions, true).await
}

// only ever called off the main thread, which is busy showing the picker
#[cfg(target_os = "ios")]
pub(crate) fn pick_file_now(_title: &str, _kind: &str, extensions: &[&str]) -> Option<PathBuf> {
    tokio::runtime::Builder::new_current_thread().build().ok()?.block_on(pick_file("", "", extensions))
}

// written here first, then hand_over asks where it goes
#[cfg(target_os = "ios")]
pub(crate) async fn save_file(_title: &str, name: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    Some(std::env::temp_dir().join(name))
}

#[cfg(target_os = "android")]
pub(crate) async fn pick_file(_title: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "android")]
pub(crate) async fn pick_files(_title: &str, _kind: &str, _extensions: &[&str]) -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(target_os = "android")]
pub(crate) fn pick_file_now(_title: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(target_os = "android")]
pub(crate) async fn save_file(_title: &str, _name: &str, _kind: &str, _extensions: &[&str]) -> Option<PathBuf> {
    None
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) async fn pick_folder(_title: &str) -> Option<PathBuf> {
    None
}

// a saved file is already where people chose, except on an iphone, which asks now; false when they changed their mind
pub(crate) async fn hand_over(_file: &Path) -> bool {
    #[cfg(target_os = "ios")]
    return crate::ios::export(_file).await;
    #[cfg(not(target_os = "ios"))]
    true
}

// the one folder an iphone's songs are kept in, which the files app shows too
pub(crate) fn songs_folder() -> Option<String> {
    let home = std::env::var_os("HOME").filter(|_| cfg!(target_os = "ios"))?;
    Some(PathBuf::from(home).join("Documents").to_string_lossy().into_owned())
}

// copies a picked song into the songs folder, true when it's there
pub(crate) fn keep_song(picked: &Path) -> bool {
    songs_folder().is_some_and(|folder| copy_in(picked, Path::new(&folder)))
}

fn copy_in(picked: &Path, folder: &Path) -> bool {
    let (Some(stem), Some(extension)) = (picked.file_stem(), picked.extension()) else { return false };
    let (stem, extension) = (stem.to_string_lossy(), extension.to_string_lossy());
    let same = |a: &Path, b: &Path| std::fs::metadata(a).ok().map(|m| m.len()) == std::fs::metadata(b).ok().map(|m| m.len());
    let _ = std::fs::create_dir_all(folder);
    for n in 1..1000 {
        let to = folder.join(if n == 1 { format!("{stem}.{extension}") } else { format!("{stem} {n}.{extension}") });
        if !to.exists() {
            return std::fs::copy(picked, to).is_ok();
        }
        // the same song picked twice stays one
        if same(&to, picked) {
            return true;
        }
    }
    false
}

// a file this app saved, wherever its own folder is now, since an iphone moves that when the app updates
pub(crate) fn rehome(path: &Path) -> PathBuf {
    match std::env::var_os("HOME").filter(|_| cfg!(target_os = "ios")) {
        Some(home) => under_home(path, Path::new(&home)),
        None => path.to_path_buf(),
    }
}

fn under_home(path: &Path, home: &Path) -> PathBuf {
    let parts: Vec<_> = path.components().collect();
    match parts.windows(2).position(|pair| pair[0].as_os_str() == "Library" && pair[1].as_os_str() == "Application Support") {
        Some(at) => home.join(parts[at..].iter().collect::<PathBuf>()),
        None => path.to_path_buf(),
    }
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

// the screen stays on while someone reads the words off it with their hands on nothing
pub(crate) fn keep_lit(_on: bool) {
    #[cfg(target_os = "ios")]
    crate::ios::keep_lit(_on);
    #[cfg(windows)]
    {
        extern "system" {
            fn SetThreadExecutionState(state: u32) -> u32;
        }
        const CONTINUOUS: u32 = 0x8000_0000;
        const DISPLAY: u32 = 0x2;
        // safety: takes a plain number, and lasts until this same thread calls it again
        unsafe { SetThreadExecutionState(if _on { CONTINUOUS | DISPLAY } else { CONTINUOUS }) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_is_found_after_the_app_folder_moves() {
        let now = Path::new("/var/mobile/Containers/Data/Application/NEW");
        let saved = "/var/mobile/Containers/Data/Application/OLD/Library/Application Support/Hummoth/playlist_covers/a.jpg";
        assert_eq!(under_home(Path::new(saved), now), now.join("Library/Application Support/Hummoth/playlist_covers/a.jpg"));
        assert_eq!(under_home(Path::new("/tmp/a.jpg"), now), Path::new("/tmp/a.jpg"));
    }

    #[test]
    fn songs_with_the_same_name_are_both_kept_and_the_same_song_once() {
        let dir = std::env::temp_dir().join(format!("hummoth-keep-{}", std::process::id()));
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        let song = from.join("Song.mp3");
        for (bytes, files) in [("one", 1), ("one", 1), ("another", 2), ("another", 2)] {
            std::fs::write(&song, bytes).unwrap();
            assert!(copy_in(&song, &to));
            assert_eq!(std::fs::read_dir(&to).unwrap().count(), files, "{bytes}");
        }
        assert!(!copy_in(&from.join("gone.mp3"), &to));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
