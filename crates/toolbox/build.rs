use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/blj_tools.ico");
    println!("cargo:rerun-if-changed=../../assets/blj_tools.rc");
    println!("cargo:rerun-if-changed=../../target/x86_64-pc-windows-gnullvm/release/blj_xaml_tap.dll");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    // Bundle `blj_xaml_tap.dll` into `$OUT_DIR/blj_xaml_tap.dll` when built (or empty placeholder for unit tests)
    let tap_out = out_dir.join("blj_xaml_tap.dll");
    let candidates = [
        PathBuf::from("../../target/x86_64-pc-windows-gnullvm/release/blj_xaml_tap.dll"),
        PathBuf::from("../../target/release/blj_xaml_tap.dll"),
    ];
    if let Some(src) = candidates.iter().find(|p| p.is_file()) {
        let _ = std::fs::copy(src, &tap_out);
    } else {
        let _ = std::fs::write(&tap_out, []);
    }

    let res_obj = out_dir.join("blj_tools_res.o");
    let rc_path = PathBuf::from("../../assets/blj_tools.rc");

    if !rc_path.is_file() {
        return;
    }

    for tool in ["llvm-windres", "x86_64-w64-mingw32-windres", "windres"] {
        if let Ok(st) = Command::new(tool)
            .args([
                "-I",
                "../../assets",
                "-i",
                rc_path.to_str().unwrap(),
                "-o",
                res_obj.to_str().unwrap(),
                "-O",
                "coff",
            ])
            .status()
        {
            if st.success() {
                println!("cargo:rustc-link-arg={}", res_obj.display());
                return;
            }
        }
    }
}
