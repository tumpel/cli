#[path = "release_version.rs"]
mod release_version;

#[path = "generate_api.rs"]
mod generate_api;

fn main() -> Result<(), String> {
    release_version::release_version()?;
    let out_dir = std::env::var_os("OUT_DIR").ok_or("cargo set no OUT_DIR for the build script")?;
    generate_api::generate_api(std::path::Path::new(&out_dir))
}
