// Embeds res/app.rc (Windows manifest: per-monitor DPI v2, long paths; the
// app icon).
fn main() {
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/pixelperch.ico");
    // Its DLLs come from System32 only: the setup runs in the downloads
    // folder, where anyone's DLL may lie, and asks for an administrator.
    println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    embed_resource::compile("res/app.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to compile res/app.rc");
}
