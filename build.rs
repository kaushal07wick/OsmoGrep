use flate2::{write::DeflateEncoder, Compression};
use std::{env, fs::File, io, path::PathBuf};

fn main() -> io::Result<()> {
    const RENDERER: &str = "terminal-ui/bundle/renderer.mjs";
    println!("cargo:rerun-if-changed={RENDERER}");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("renderer.deflate");
    let mut encoder = DeflateEncoder::new(File::create(output)?, Compression::best());
    io::copy(&mut File::open(RENDERER)?, &mut encoder)?;
    encoder.finish()?;
    Ok(())
}
