use crate::api::types::{
    ConfigFileDigest, ConfigFileWrite, ConfigPersona, InlineConfigFile, InlineConfigFileSource, InlinePersonaFile,
    InlinePersonaFileSource, LocalFilePath, PersonaFile, PersonaFileContent, PersonaFileLimit, PersonaFileMediaType,
    PersonaFilePath, PersonaFileSize, PersonaFileUploadRequest, PersonaFileWrite, Sha256Digest, StoredConfigFile,
    StoredConfigFileSource, StoredPersonaFile, StoredPersonaFileSource, TenantConfig,
};
use crate::api::{Client, ClientInfo};
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ring::digest::{digest as hash, SHA256};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

const LEGACY_FILE_MEDIA_TYPE: &str = "application/octet-stream";
const UPLOAD_LIMIT: Duration = Duration::from_secs(300);

pub fn compatible_file(file: PersonaFile, endpoint: &str) -> Result<PersonaFile> {
    let PersonaFile::Unrecognised(mut value) = file else {
        return Ok(file);
    };
    if value.get("mediaType").is_some()
        || !matches!(
            value.get("source").and_then(serde_json::Value::as_str),
            Some("Inline" | "Stored")
        )
    {
        return Err(crate::unrecognised_response(endpoint).into());
    }
    value["mediaType"] = serde_json::Value::from(LEGACY_FILE_MEDIA_TYPE);
    match serde_json::from_value(value) {
        Ok(PersonaFile::Unrecognised(_)) | Err(_) => Err(crate::unrecognised_response(endpoint).into()),
        Ok(file) => Ok(file),
    }
}

fn binary_media_type() -> Result<PersonaFileMediaType> {
    crate::sessions::parsed("mediaType", LEGACY_FILE_MEDIA_TYPE)
}

pub struct LocalFile {
    pub from: LocalFilePath,
    pub digest: String,
    pub bytes: Vec<u8>,
}

impl LocalFile {
    fn size(&self) -> i64 {
        i64::try_from(self.bytes.len()).unwrap_or(i64::MAX)
    }
}

pub fn media_type_for_path(path: &str) -> &'static str {
    let extension = Path::new(path)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("md" | "markdown") => "text/markdown",
        Some("json") => "application/json",
        Some("toml") => "application/toml",
        Some("yaml" | "yml") => "application/yaml",
        Some("xml") => "application/xml",
        Some("txt" | "cfg" | "conf" | "ini" | "env" | "sh") => "text/plain",
        Some("csv") => "text/csv",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("js" | "mjs" | "cjs") => "text/javascript",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn is_text_media_type(media_type: &str) -> bool {
    let essence = media_type.split(';').next().unwrap_or(media_type).trim();
    essence
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("text/"))
        || essence.eq_ignore_ascii_case("application/json")
        || essence.eq_ignore_ascii_case("application/toml")
        || essence.eq_ignore_ascii_case("application/yaml")
        || essence.eq_ignore_ascii_case("application/x-yaml")
        || essence.eq_ignore_ascii_case("application/xml")
        || essence.eq_ignore_ascii_case("application/javascript")
        || essence.eq_ignore_ascii_case("application/ecmascript")
        || essence
            .rsplit_once('+')
            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case("json") || suffix.eq_ignore_ascii_case("xml"))
}

pub fn display_inline_content(content: &str, media_type: &str, digest: &str) -> Option<String> {
    if !is_text_media_type(media_type) || sha256(content.as_bytes()) == digest {
        return None;
    }
    let Ok(bytes) = STANDARD.decode(content) else {
        return None;
    };
    if sha256(&bytes) != digest {
        return None;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return None;
    };
    Some(text)
}

pub fn sha256(bytes: &[u8]) -> String {
    hash(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

fn read_file(base: &Path, from: &LocalFilePath) -> Result<LocalFile> {
    let local: PathBuf = base.join(from.as_str());
    let size = std::fs::metadata(&local)
        .with_context(|| format!("reading {}, a persona file the config names", local.display()))?
        .len();
    if i64::try_from(size).unwrap_or(i64::MAX) > PersonaFileLimit::PERSONA_BYTES {
        bail!(
            "{} is {size} bytes, over the {}-byte cap on a persona's files; trim it",
            local.display(),
            PersonaFileLimit::PERSONA_BYTES
        );
    }
    let bytes = std::fs::read(&local).with_context(|| format!("reading {}", local.display()))?;
    Ok(LocalFile {
        from: from.clone(),
        digest: sha256(&bytes),
        bytes,
    })
}

pub fn read(config_file: &Path, config: &TenantConfig) -> Result<Vec<LocalFile>> {
    let base = config_file.parent().unwrap_or_else(|| Path::new("."));
    let froms: BTreeMap<&str, &LocalFilePath> = config
        .personas
        .iter()
        .flat_map(|persona| match persona {
            ConfigPersona::Name(persona) => persona.files.as_slice(),
            ConfigPersona::Names(persona) => persona.files.as_slice(),
            ConfigPersona::Unrecognised(_) => &[],
        })
        .map(|file| (file.from.as_str(), &file.from))
        .collect();
    froms.values().map(|from| read_file(base, from)).collect()
}

pub fn digest(file: &LocalFile) -> Result<ConfigFileDigest> {
    Ok(ConfigFileDigest {
        digest: file
            .digest
            .clone()
            .try_into()
            .map_err(|error| anyhow!("{} has no usable digest: {error}", *file.from))?,
        from: file.from.clone(),
        media_type: binary_media_type()?,
        size_bytes: PersonaFileSize(file.size()),
    })
}

pub async fn upload(client: &Client, bytes: &[u8], rerun: &str) -> Result<(Sha256Digest, PersonaFileSize)> {
    let digest = sha256(bytes);
    let request = PersonaFileUploadRequest {
        digest: digest
            .clone()
            .try_into()
            .map_err(|error| anyhow!("the digest {digest} is not usable: {error}"))?,
        size_bytes: PersonaFileSize(i64::try_from(bytes.len()).unwrap_or(i64::MAX)),
    };
    let presigned = crate::answered(client.personas_upload_file(&request).await, || {
        client.baseurl().to_string()
    })?;
    let response = reqwest::Client::new()
        .put(presigned.upload_url.as_str())
        .timeout(UPLOAD_LIMIT)
        .body(bytes.to_vec())
        .send()
        .await
        .context("uploading a persona file to its presigned URL")?;
    let status = response.status();
    if !status.is_success() {
        bail!("the store refused the persona file upload with {status}; run {rerun} again for a fresh URL");
    }
    Ok((request.digest, request.size_bytes))
}

fn stored(file: &LocalFile) -> Result<ConfigFileWrite> {
    let stored = digest(file)?;
    Ok(StoredConfigFile {
        digest: stored.digest,
        from: stored.from,
        media_type: stored.media_type,
        size_bytes: stored.size_bytes,
        source: StoredConfigFileSource::Stored,
    }
    .into())
}

enum Placement {
    Inline(PersonaFileContent),
    Stored(Sha256Digest, PersonaFileSize),
}

async fn place(client: &Client, bytes: &[u8], what: &str, rerun: &str) -> Result<Placement> {
    if i64::try_from(bytes.len()).unwrap_or(i64::MAX) <= PersonaFileLimit::INLINE_FILE_BYTES {
        return Ok(Placement::Inline(
            STANDARD
                .encode(bytes)
                .try_into()
                .map_err(|error| anyhow!("{what} does not fit inline: {error}"))?,
        ));
    }
    let (digest, size_bytes) = upload(client, bytes, rerun).await?;
    Ok(Placement::Stored(digest, size_bytes))
}

pub async fn write(client: &Client, file: &LocalFile, held: bool) -> Result<ConfigFileWrite> {
    if held {
        return stored(file);
    }
    Ok(
        match place(client, &file.bytes, &file.from, "tumpel config apply").await? {
            Placement::Inline(content) => InlineConfigFile {
                content,
                from: file.from.clone(),
                media_type: binary_media_type()?,
                source: InlineConfigFileSource::Inline,
            }
            .into(),
            Placement::Stored(digest, size_bytes) => StoredConfigFile {
                digest,
                from: file.from.clone(),
                media_type: binary_media_type()?,
                size_bytes,
                source: StoredConfigFileSource::Stored,
            }
            .into(),
        },
    )
}

pub async fn persona_file(
    client: &Client,
    path: PersonaFilePath,
    local: &Path,
    rerun: &str,
) -> Result<PersonaFileWrite> {
    let bytes =
        std::fs::read(local).with_context(|| format!("reading {}, the persona file for {}", local.display(), *path))?;
    Ok(
        match place(client, &bytes, &local.display().to_string(), rerun).await? {
            Placement::Inline(content) => InlinePersonaFile {
                content,
                path,
                media_type: binary_media_type()?,
                source: InlinePersonaFileSource::Inline,
            }
            .into(),
            Placement::Stored(digest, size_bytes) => StoredPersonaFile {
                digest,
                path,
                media_type: binary_media_type()?,
                size_bytes,
                source: StoredPersonaFileSource::Stored,
            }
            .into(),
        },
    )
}
