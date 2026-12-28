// build.rs
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

use flate2::{Compression, write::GzEncoder};

fn main() -> anyhow::Result<()> {
    bd(build_data::set_GIT_BRANCH())?;
    bd(build_data::set_GIT_COMMIT())?;
    bd(build_data::set_SOURCE_TIMESTAMP())?;
    bd(build_data::set_RUSTC_VERSION())?;
    bd(build_data::no_debug_rebuilds())?;

    // Necessary because of this issue: https://github.com/rust-lang/cargo/issues/9641
    // see also https://github.com/rust-lang/cargo/issues/9554

    embuild::build::CfgArgs::output_propagated("ESP_IDF")?;
    embuild::build::LinkArgs::output_propagated("ESP_IDF")?;
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    build_static_assets(&out_dir)?;
    build_ota_key(&out_dir)?;

    Ok(())
}

fn bd(result: Result<(), String>) -> anyhow::Result<()> {
    result.map_err(anyhow::Error::msg)
}

/// Embed the public key made by `make_ota_key`, if there is one.
fn build_ota_key(out_dir: &Path) -> anyhow::Result<()> {
    // SubjectPublicKeyInfo header of an uncompressed P-256 point.
    const P256_HEADER: [u8; 27] = [
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x08, 0x2A, 0x86, 0x48,
        0xCE, 0x3D, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
    ];
    // Watch the directory, since Cargo would rebuild every time for a missing file.
    println!("cargo:rerun-if-changed=keys");
    let source = match fs::read("keys/ota_public_key.der") {
        Ok(key) => {
            anyhow::ensure!(
                key.len() == 91 && key.starts_with(&P256_HEADER),
                "keys/ota_public_key.der is not a P-256 public key"
            );
            format!("Some(&{key:?})")
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "None".to_owned(),
        Err(error) => return Err(error.into()),
    };
    fs::write(out_dir.join("ota_public_key.rs"), source)?;
    Ok(())
}

fn build_static_assets(out_dir: &Path) -> anyhow::Result<()> {
    compress_asset("static/form.js", out_dir.join("form.js.gz"))?;
    compress_asset("static/index.css", out_dir.join("index.css.gz"))?;
    compress_asset("static/favicon.ico", out_dir.join("favicon.ico.gz"))?;
    Ok(())
}

fn compress_asset(src: &str, dst: PathBuf) -> anyhow::Result<()> {
    println!("cargo:rerun-if-changed={src}");

    let bytes = fs::read(src)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&bytes)?;
    let compressed = encoder.finish()?;
    fs::write(dst, compressed)?;
    Ok(())
}
// EOF
