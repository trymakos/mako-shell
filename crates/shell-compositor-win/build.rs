//! Precompiles the HLSL shaders with Windows' FXC at build time.
//!
//! Extracted from the legacy `shell/platform-windows/build.rs` at `bd5419d`.
//! The legacy build compiled ten shader sources for the whole shell; this
//! slice compiles only the Dock glass, wide-blur and icon-overlay programs.
//! A machine without `d3dcompiler_47` falls back to compiling at startup.

use std::path::{Path, PathBuf};
use std::{env, fs};

type Entry = (&'static str, &'static str);

const SHADERS: &[(&str, &str, &[Entry])] = &[
    (
        "dock_glass.hlsl",
        "src/dock_glass.hlsl",
        &[("dock_vertex", "vs_4_0"), ("dock_pixel", "ps_4_0")],
    ),
    (
        "glass_blur.hlsl",
        "src/glass_blur.hlsl",
        &[("blur", "ps_4_0")],
    ),
    (
        "dock_ui.hlsl",
        "src/dock_ui.hlsl",
        &[("overlay_vertex", "vs_4_0"), ("overlay_pixel", "ps_4_0")],
    ),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (_, file, _) in SHADERS {
        println!("cargo:rerun-if-changed={file}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let table = if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        compiled(&out)
    } else {
        String::new()
    };
    let table = format!("&[\n{table}]\n");
    fs::write(out.join("shaders.rs"), table).expect("the table of compiled shaders");
}

#[cfg(windows)]
fn compiled(out: &Path) -> String {
    let programs: Vec<_> = SHADERS
        .iter()
        .flat_map(|&(name, file, entries)| {
            entries
                .iter()
                .map(move |&(entry, profile)| (name, file, entry, profile))
        })
        .collect();
    std::thread::scope(|scope| {
        let jobs: Vec<_> = programs
            .iter()
            .map(|&(name, file, entry, profile)| {
                scope.spawn(move || {
                    let source = fs::read(file).unwrap_or_else(|error| panic!("{file}: {error}"));
                    let code = fxc::compile(&source, name, entry, profile)
                        .unwrap_or_else(|error| panic!("{file}, {entry}: {error}"));
                    let path = out.join(format!("{entry}.cso"));
                    fs::write(&path, code).expect("a compiled shader");
                    format!("({name:?}, {entry:?}, {profile:?}, include_bytes!({path:?})),\n")
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().expect("a shader that compiles"))
            .collect()
    })
}

#[cfg(not(windows))]
fn compiled(_out: &Path) -> String {
    String::new()
}

/// The compiler that ships with Windows.
#[cfg(windows)]
mod fxc {
    use std::ffi::{CString, c_char, c_void};
    use std::ptr::{null, null_mut};

    #[repr(C)]
    struct Blob {
        methods: *const BlobMethods,
    }

    #[repr(C)]
    struct BlobMethods {
        query_interface: *const c_void,
        add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut Blob) -> u32,
        pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
        size: unsafe extern "system" fn(*mut Blob) -> usize,
    }

    #[link(name = "d3dcompiler_47", kind = "raw-dylib")]
    unsafe extern "system" {
        fn D3DCompile(
            source: *const c_void,
            size: usize,
            name: *const c_char,
            defines: *const c_void,
            include: *const c_void,
            entry: *const c_char,
            target: *const c_char,
            flags: u32,
            effect_flags: u32,
            code: *mut *mut Blob,
            errors: *mut *mut Blob,
        ) -> i32;
    }

    const OPTIMIZATION_LEVEL3: u32 = 1 << 15;

    fn taken(blob: *mut Blob) -> Vec<u8> {
        if blob.is_null() {
            return Vec::new();
        }
        // SAFETY: A live blob of the compiler's, copied and then released once.
        unsafe {
            let methods = &*(*blob).methods;
            let bytes =
                std::slice::from_raw_parts((methods.pointer)(blob), (methods.size)(blob)).to_vec();
            (methods.release)(blob);
            bytes
        }
    }

    pub fn compile(
        source: &[u8],
        name: &str,
        entry: &str,
        profile: &str,
    ) -> Result<Vec<u8>, String> {
        let [name, entry, profile] =
            [name, entry, profile].map(|text| CString::new(text).expect("no zeros"));
        let (mut code, mut errors) = (null_mut(), null_mut());
        // SAFETY: Valid source, C strings and out-pointers for the call duration.
        let result = unsafe {
            D3DCompile(
                source.as_ptr().cast(),
                source.len(),
                name.as_ptr(),
                null(),
                null(),
                entry.as_ptr(),
                profile.as_ptr(),
                OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                &mut errors,
            )
        };
        let (code, errors) = (taken(code), taken(errors));
        if result < 0 {
            Err(String::from_utf8_lossy(&errors).into_owned())
        } else {
            Ok(code)
        }
    }
}
