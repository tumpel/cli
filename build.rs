#[path = "release_version.rs"]
mod release_version;

#[path = "generate_api.rs"]
mod generate_api;

const PROTOCOL_VERSION: &str = "2.0.0-rc.86";
const OPENAPI_SHA256: &str = "8a9f50604ded51dd84471c195f7ff2314569756e4d5d5de3c2c724a344f646d8";

fn main() -> Result<(), String> {
    release_version::release_version()?;
    let out_dir = std::env::var_os("OUT_DIR").ok_or("cargo set no OUT_DIR for the build script")?;
    generate_api::generate_api(std::path::Path::new(&out_dir))
}
