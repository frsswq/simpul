//! Embed Windows icon and version metadata into the `simpul.exe` binary.

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/simpul.rc");
    println!("cargo:rerun-if-changed=assets/icons/simpul.ico");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let result = embed_resource::compile_for(
            "assets/icons/simpul.rc",
            ["simpul"],
            embed_resource::ParamsIncludeDirs(&["assets/icons"]),
        );
        if let Err(err) = result.manifest_required() {
            println!("cargo:warning=Failed to embed Windows icon resource: {err}");
            std::process::exit(1);
        }
    }
}
