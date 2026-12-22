#[path = "release_version.rs"]
mod release_version;

#[path = "generate_api.rs"]
mod generate_api;

const PROTOCOL_VERSION: &str = "2.0.0-rc.60";
const OPENAPI_SHA256: &str = "6e307043b01f3d6e18add7080251861703776ebd8a5bc4b071a822a532cf3845";

fn main() -> Result<(), String> {
    release_version::release_version()?;
    let out_dir = std::env::var_os("OUT_DIR").ok_or("cargo set no OUT_DIR for the build script")?;
    generate_api::generate_api(std::path::Path::new(&out_dir))
}
