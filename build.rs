#[path = "release_version.rs"]
mod release_version;

#[path = "generate_api.rs"]
mod generate_api;

const PROTOCOL_VERSION: &str = "2.0.0-rc.92";
const OPENAPI_SHA256: &str = "b35ade195d3f4f8fbe234210d34e65c160978c5d8d1b44a0385443dc93d974c6";

fn main() -> Result<(), String> {
    release_version::release_version()?;
    let out_dir = std::env::var_os("OUT_DIR").ok_or("cargo set no OUT_DIR for the build script")?;
    generate_api::generate_api(std::path::Path::new(&out_dir))
}
