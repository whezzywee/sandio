fn main() {
    println!("cargo:rerun-if-changed=src/native");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .flag("/EHsc")
        .file("src/native/media.cpp")
        .compile("sandio_media");
    for lib in [
        "mfplat",
        "d3d11",
        "mf",
        "mfreadwrite",
        "mfuuid",
        "wmcodecdspuuid",
        "ole32",
        "oleaut32",
        "strmiids",
        "uuid",
    ] {
        println!("cargo:rustc-link-lib={lib}");
    }
    println!("cargo:rerun-if-changed=assets/sandio.ico");
    println!("cargo:rerun-if-changed=assets/icon.rc");
    embed_resource::compile("assets/icon.rc", embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
