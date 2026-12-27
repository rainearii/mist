fn main() {
    println!("cargo:rerun-if-changed=mist.rc");
    println!("cargo:rerun-if-changed=mist.manifest");
    println!("cargo:rerun-if-changed=../../desktop/icons/icon.ico");
    embed_resource::compile("mist.rc", embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the M*st launcher icon and manifest");
}
