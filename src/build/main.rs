#[cfg(feature = "web")]
mod embed;

#[cfg(feature = "web")]
fn main() -> anyhow::Result<()> {
    println!("cargo:rerun-if-env-changed=FOURDT_UI_DIR");
    embed::run().map_err(|error| {
        error.context(
            "Set FOURDT_UI_DIR to a complete Standalone v1 bundle or build without --features web",
        )
    })
}

#[cfg(not(feature = "web"))]
fn main() {}
