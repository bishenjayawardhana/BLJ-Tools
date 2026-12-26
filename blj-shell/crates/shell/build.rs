//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/blj-shell.ico").set_manifest_file("res/blj-shell.manifest").set("CompanyName", "BLJ Tools").set("ProductName", "BLJ Glass Shell").set("FileDescription", "BLJ Glass Shell").set("LegalCopyright", "BLJ Tools contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
