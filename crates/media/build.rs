//! Copies the FFmpeg DLLs next to the built programs and tests, so they start without PATH changes.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    let Some(ffmpeg) = std::env::var_os("FFMPEG_DIR").map(PathBuf::from) else {
        println!("cargo:warning=FFMPEG_DIR is not set; FFmpeg DLLs were not copied");
        return;
    };
    let bin = ffmpeg.join("bin");
    println!("cargo:rerun-if-changed={}", bin.display());

    // OUT_DIR lives under target/<profile>/build/...; the programs are placed in target/<profile>.
    // Tests and `cargo run` get the DLLs through the runner in .cargo/config.toml instead.
    let Some(profile_dir) = std::env::var_os("OUT_DIR")
        .map(PathBuf::from)
        .and_then(|out| {
            out.ancestors()
                .find(|dir| dir.file_name().is_some_and(|name| name == "build"))
                .and_then(Path::parent)
                .map(Path::to_path_buf)
        })
    else {
        println!("cargo:warning=cannot find the target folder; FFmpeg DLLs were not copied");
        return;
    };

    if let Err(err) = copy_dlls(&bin, &profile_dir) {
        println!(
            "cargo:warning=cannot copy FFmpeg DLLs to {}: {err}",
            profile_dir.display()
        );
    }
}

fn copy_dlls(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
            && let Some(name) = path.file_name()
        {
            let dest = to.join(name);
            let fresh = match (std::fs::metadata(&path), std::fs::metadata(&dest)) {
                (Ok(src), Ok(dst)) => src.len() == dst.len(),
                _ => false,
            };
            if !fresh {
                std::fs::copy(&path, &dest)?;
            }
        }
    }
    Ok(())
}
