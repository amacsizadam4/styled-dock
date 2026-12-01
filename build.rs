fn main() {
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    println!("cargo:rerun-if-changed=assets/settings/styled-dock.png");
    println!("cargo:rerun-if-changed=assets/settings/windows.png");
    embed_resource::compile("resources/app.rc", embed_resource::NONE)
        .manifest_required()
        .expect("embed the Windows application manifest");
}
