#[path = "release_version.rs"]
mod release_version;

#[path = "generate_api.rs"]
mod generate_api;

const PROTOCOL_VERSION: &str = "2.0.0-rc.56";
const OPENAPI_SHA256: &str = "14a9511fa2e48f6a94e255ffd410738e00f9771d53c0346bdcb3753baf7b4a23";

fn main() -> Result<(), String> {
    release_version::release_version()?;
    let out_dir = std::env::var_os("OUT_DIR").ok_or("cargo set no OUT_DIR for the build script")?;
    generate_api::generate_api(std::path::Path::new(&out_dir))
}
