#[path = "release_version.rs"]
mod release_version;

#[path = "generate_api.rs"]
mod generate_api;

const PROTOCOL_VERSION: &str = "2.0.0-rc.61";
const OPENAPI_SHA256: &str = "30ed758110644034fbd9a4c8a3a8f651c8bb3952e3969c689d758de3e00a4b50";

fn main() -> Result<(), String> {
    release_version::release_version()?;
    let out_dir = std::env::var_os("OUT_DIR").ok_or("cargo set no OUT_DIR for the build script")?;
    generate_api::generate_api(std::path::Path::new(&out_dir))
}
