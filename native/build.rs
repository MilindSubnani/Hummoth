// gives the windows program its icon and name, the mac takes them from the app bundle and linux from the .desktop file
fn main() {
    sound_engine();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app-icons/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app-icons/icon.ico");
        res.set("ProductName", "Hummoth");
        res.set("FileDescription", "Hummoth");
        let _ = res.compile();
    }
    #[cfg(not(windows))]
    cross_icon();
}

// mochy's mixer and 3d room, c++ from the android app, with jamesdsp's script language in c
fn sound_engine() {
    println!("cargo:rerun-if-changed=dsp");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let files = |dir: &str, extension: &str| {
        let (mut found, mut dirs) = (Vec::new(), vec![std::path::PathBuf::from(dir)]);
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == extension) {
                    found.push(path);
                }
            }
        }
        found.sort();
        found
    };
    let build = |cpp: bool| {
        let mut build = cc::Build::new();
        build.cpp(cpp).std(if cpp { "c++17" } else if msvc { "c11" } else { "gnu11" }).opt_level(if cpp { 3 } else { 2 }).warnings(false).include("dsp/eel2").include("dsp/fx");
        // leaves out the script language's file, thread and sleep commands, so a downloaded script can only work on sound
        build.define("CUSTOM_CMD", None).define("MOCHY_EEL_SANDBOX", None);
        if msvc {
            // the scripts' c uses gnu extensions that microsoft's own compiler doesn't have
            build.compiler("clang-cl").define("_USE_MATH_DEFINES", None).define("_CRT_SECURE_NO_WARNINGS", None);
            // github's clang is a little older than its newest microsoft headers ask for
            build.define("_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH", None);
        }
        build
    };
    let mut scripts = build(false);
    for warning in ["implicit-function-declaration", "int-conversion", "incompatible-pointer-types", "implicit-int"] {
        scripts.flag_if_supported(format!("-Wno-error={warning}"));
    }
    build(true).files(files("dsp", "cpp")).compile("hummothsound");
    scripts.files(files("dsp/eel2", "c")).compile("hummothscripts");
}

// built for windows from a mac or linux there's no rc.exe, so the icon goes in as a ready .res file the msvc linker reads itself
#[cfg(not(windows))]
fn cross_icon() {
    let for_windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !for_windows || !msvc {
        return;
    }
    let Some(res) = std::fs::read("assets/app-icons/icon.ico").ok().and_then(|ico| icon_res(&ico)) else { return };
    let Ok(out) = std::env::var("OUT_DIR") else { return };
    let path = std::path::Path::new(&out).join("icon.res");
    if std::fs::write(&path, res).is_ok() {
        println!("cargo:rustc-link-arg-bins={}", path.display());
    }
}

// a .res file, an empty first entry, one icon entry per picture in the .ico, then the icon group that lists them
#[cfg(not(windows))]
fn icon_res(ico: &[u8]) -> Option<Vec<u8>> {
    let word = |i: usize| Some(u16::from_le_bytes(ico.get(i..i + 2)?.try_into().ok()?));
    let dword = |i: usize| Some(u32::from_le_bytes(ico.get(i..i + 4)?.try_into().ok()?) as usize);
    let count = word(4)?;
    let mut res = Vec::new();
    push_resource(&mut res, 0, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0];
    group.extend_from_slice(&count.to_le_bytes());
    for i in 0..count as usize {
        let entry = 6 + i * 16;
        let (size, offset) = (dword(entry + 8)?, dword(entry + 12)?);
        let id = i as u16 + 1;
        push_resource(&mut res, 3, id, 0x1010, ico.get(offset..offset + size)?);
        // the group keeps each picture's size, colours and byte count, then the id it was stored under
        group.extend_from_slice(ico.get(entry..entry + 12)?);
        group.extend_from_slice(&id.to_le_bytes());
    }
    push_resource(&mut res, 14, 1, 0x1030, &group);
    Some(res)
}

// one entry, data size, a 32 byte header naming its type and id by number, memory flags and language, then the data padded to four bytes
#[cfg(not(windows))]
fn push_resource(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    let language: u16 = if kind == 0 { 0 } else { 0x0409 };
    res.extend_from_slice(&(data.len() as u32).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&[0xff, 0xff]);
    res.extend_from_slice(&kind.to_le_bytes());
    res.extend_from_slice(&[0xff, 0xff]);
    res.extend_from_slice(&id.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&language.to_le_bytes());
    res.extend_from_slice(&[0; 8]);
    res.extend_from_slice(data);
    while res.len() % 4 != 0 {
        res.push(0);
    }
}
