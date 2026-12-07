use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/wping.ico");
    println!("cargo:rerun-if-changed=assets/wping.manifest");
    println!("cargo:rerun-if-changed=assets/wping.rc");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_obj = out_dir.join("wping_res.o");

    let status = Command::new("windres")
        .args([
            "-I",
            "assets",
            "assets/wping.rc",
            "-O",
            "coff",
            "-o",
            res_obj.to_str().expect("utf8 path"),
        ])
        .status();

    match status {
        Ok(s) if s.success() => {
            let p = res_obj.to_string_lossy();
            println!("cargo:rustc-link-arg-bin=wping={}", p);
            println!("cargo:rustc-link-arg-bin=WPing_Setup={}", p);
        }
        Ok(s) => panic!("windres failed with status: {}", s),
        Err(e) => panic!("failed to run windres: {}", e),
    }
}
