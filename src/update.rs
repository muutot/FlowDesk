//! Signed update manifest verification, staging and settings.
//!
//! The updater never installs automatically. A release publishes `latest.json`
//! plus a detached Ed25519 signature (`latest.json.sig`); this module verifies
//! the raw manifest bytes with the embedded public key *before* parsing JSON,
//! rejects downgrades and mismatched versions, caps the package size, checks
//! the signed SHA-256 and the release `sha256sums.txt`, and keeps a verified
//! installer staged for an explicit install. No network code lives here: the
//! desktop layer supplies an [`UpdateFetcher`].

use base64::Engine;
use chrono::DateTime;
use flowdesk_common::date::parse_canonical_date;
use ring::signature::{self, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fmt;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const UPDATE_SCHEMA_VERSION: u32 = 1;
pub const UPDATE_SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const UPDATE_SETTINGS_FILE: &str = "update-settings.json";
pub const UPDATE_DIR: &str = "updates";
pub const STAGED_UPDATE_FILE: &str = "staged.json";
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_SIGNATURE_BYTES: usize = 4096;
pub const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;
pub const MAX_NOTES_CHARS: usize = 16 * 1024;
pub const MAX_UPDATE_PACKAGE_BYTES: u64 = 200 * 1024 * 1024;

pub const UPDATE_REPOSITORY: &str = "muutot/FlowDesk";
pub const UPDATE_MANIFEST_URL: &str =
    "https://github.com/muutot/FlowDesk/releases/latest/download/latest.json";
pub const UPDATE_SIGNATURE_URL: &str =
    "https://github.com/muutot/FlowDesk/releases/latest/download/latest.json.sig";
pub const UPDATE_CHECKSUMS_URL: &str =
    "https://github.com/muutot/FlowDesk/releases/latest/download/sha256sums.txt";
/// Trusted Ed25519 public key (base64 raw 32 bytes). Replace together with the
/// `FLOWDESK_UPDATE_SIGNING_KEY` release secret using
/// `node scripts/update-manifest.mjs keygen --write-public-key`.
pub const UPDATE_PUBLIC_KEY_B64: &str = include_str!("../update-public-key.txt");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    InvalidSignature,
    InvalidPublicKey,
    UnsupportedSchema(u32),
    MalformedManifest(String),
    MalformedVersion(String),
    VersionMismatch(String),
    UnsupportedAsset(String),
    PackageTooLarge(u64),
    DowngradeRejected { current: String, offered: String },
    ChecksumListInvalid(String),
    ChecksumMismatch,
    SizeMismatch { expected: u64, actual: u64 },
    StagedInvalid(String),
    Network(String),
    Io(String),
}

impl UpdateError {
    /// Stable machine-readable code for the UI; keeps offline/failure quiet.
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidSignature | Self::InvalidPublicKey => "signature_invalid",
            Self::UnsupportedSchema(_) => "schema_unsupported",
            Self::MalformedManifest(_) | Self::MalformedVersion(_) => "manifest_invalid",
            Self::VersionMismatch(_) => "version_mismatch",
            Self::UnsupportedAsset(_) => "asset_invalid",
            Self::PackageTooLarge(_) => "package_too_large",
            Self::DowngradeRejected { .. } => "downgrade_rejected",
            Self::ChecksumListInvalid(_) | Self::ChecksumMismatch => "checksum_mismatch",
            Self::SizeMismatch { .. } => "size_mismatch",
            Self::StagedInvalid(_) => "staged_invalid",
            Self::Network(_) => "offline",
            Self::Io(_) => "io_error",
        }
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSignature => write!(f, "更新清单签名验证失败"),
            Self::InvalidPublicKey => write!(f, "更新签名公钥无效"),
            Self::UnsupportedSchema(v) => write!(f, "不支持的更新清单版本：{v}"),
            Self::MalformedManifest(reason) => write!(f, "更新清单格式无效：{reason}"),
            Self::MalformedVersion(v) => write!(f, "版本号格式无效：{v}"),
            Self::VersionMismatch(reason) => write!(f, "更新版本不匹配：{reason}"),
            Self::UnsupportedAsset(reason) => write!(f, "更新安装包无效：{reason}"),
            Self::PackageTooLarge(size) => {
                write!(f, "更新安装包超过 {} MB 上限（{size} 字节）", MAX_UPDATE_PACKAGE_BYTES / (1024 * 1024))
            }
            Self::DowngradeRejected { current, offered } => {
                write!(f, "拒绝降级：当前版本 {current} 高于更新包 {offered}")
            }
            Self::ChecksumListInvalid(reason) => write!(f, "sha256sums.txt 无效：{reason}"),
            Self::ChecksumMismatch => write!(f, "安装包校验和与签名清单不一致"),
            Self::SizeMismatch { expected, actual } => {
                write!(f, "安装包大小不匹配：期望 {expected} 字节，实际 {actual} 字节")
            }
            Self::StagedInvalid(reason) => write!(f, "待安装更新无效：{reason}"),
            Self::Network(reason) => write!(f, "无法连接更新服务：{reason}"),
            Self::Io(reason) => write!(f, "更新文件读写失败：{reason}"),
        }
    }
}

impl std::error::Error for UpdateError {}

impl From<std::io::Error> for UpdateError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// Calendar-compatible semantic version (major.minor.patch with optional
/// pre-release and build metadata). Build metadata is ignored for precedence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Semver {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: Vec<String>,
}

fn parse_numeric_ident(text: &str, label: &str) -> Result<u64, UpdateError> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UpdateError::MalformedVersion(format!(
            "{label} 必须是十进制数字：{text}"
        )));
    }
    if text.len() > 1 && text.starts_with('0') {
        return Err(UpdateError::MalformedVersion(format!(
            "{label} 不能有前导零：{text}"
        )));
    }
    text.parse::<u64>()
        .map_err(|_| UpdateError::MalformedVersion(format!("{label} 超出范围：{text}")))
}

pub fn parse_semver(text: &str) -> Result<Semver, UpdateError> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed != text {
        return Err(UpdateError::MalformedVersion(text.to_string()));
    }
    let without_build = trimmed.split_once('+').map_or(trimmed, |(core, _)| core);
    if let Some((_, build)) = trimmed.split_once('+') {
        if build.is_empty()
            || build.split('.').any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(UpdateError::MalformedVersion(format!(
                "构建元数据无效：{text}"
            )));
        }
    }
    let (core, pre_text) = match without_build.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(UpdateError::MalformedVersion(format!(
            "版本号应为 major.minor.patch：{text}"
        )));
    }
    let major = parse_numeric_ident(parts[0], "主版本")?;
    let minor = parse_numeric_ident(parts[1], "次版本")?;
    let patch = parse_numeric_ident(parts[2], "修订版本")?;
    let mut pre = Vec::new();
    if let Some(pre_text) = pre_text {
        if pre_text.is_empty() {
            return Err(UpdateError::MalformedVersion(format!(
                "预发布标识不能为空：{text}"
            )));
        }
        for part in pre_text.split('.') {
            if part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(UpdateError::MalformedVersion(format!(
                    "预发布标识无效：{text}"
                )));
            }
            if part.bytes().all(|b| b.is_ascii_digit())
                && part.len() > 1
                && part.starts_with('0')
            {
                return Err(UpdateError::MalformedVersion(format!(
                    "预发布数字标识不能有前导零：{text}"
                )));
            }
            pre.push(part.to_string());
        }
    }
    Ok(Semver {
        major,
        minor,
        patch,
        pre,
    })
}

impl Ord for Semver {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (left, right) in self.pre.iter().zip(&other.pre) {
                        let order = match (
                            left.bytes().all(|b| b.is_ascii_digit()),
                            right.bytes().all(|b| b.is_ascii_digit()),
                        ) {
                            (true, true) => left
                                .len()
                                .cmp(&right.len())
                                .then_with(|| left.cmp(right)),
                            (true, false) => Ordering::Less,
                            (false, true) => Ordering::Greater,
                            (false, false) => left.cmp(right),
                        };
                        if order != Ordering::Equal {
                            return order;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            })
    }
}

impl PartialOrd for Semver {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Semver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        Ok(())
    }
}

pub fn compare_versions(current: &str, offered: &str) -> Result<Ordering, UpdateError> {
    Ok(parse_semver(offered)?.cmp(&parse_semver(current)?))
}

pub fn expected_installer_name(version: &str) -> String {
    format!("FlowDesk_{version}_x64-setup.exe")
}

pub fn expected_asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/{UPDATE_REPOSITORY}/releases/download/{tag}/{name}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateAssetKind {
    Nsis,
    Portable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub kind: UpdateAssetKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateManifest {
    pub schema_version: u32,
    pub version: String,
    pub tag: String,
    pub published_at: String,
    pub notes: String,
    pub assets: Vec<UpdateAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRelease {
    pub version: String,
    pub tag: String,
    pub published_at: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDecision {
    UpToDate { current: String, latest: String },
    Available(UpdateRelease),
}

fn is_lower_hex_64(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Verify the detached signature over the raw manifest bytes *before* JSON
/// parsing. Signature and public key are base64 (standard alphabet).
pub fn verify_manifest_signature(
    manifest_bytes: &[u8],
    signature_text: &str,
    public_key_b64: &str,
) -> Result<(), UpdateError> {
    let engine = base64::engine::general_purpose::STANDARD;
    let signature_bytes = engine
        .decode(signature_text.trim())
        .map_err(|_| UpdateError::InvalidSignature)?;
    if signature_bytes.len() != 64 {
        return Err(UpdateError::InvalidSignature);
    }
    let key_bytes = engine
        .decode(public_key_b64.trim())
        .map_err(|_| UpdateError::InvalidPublicKey)?;
    if key_bytes.len() != 32 {
        return Err(UpdateError::InvalidPublicKey);
    }
    UnparsedPublicKey::new(&signature::ED25519, key_bytes)
        .verify(manifest_bytes, &signature_bytes)
        .map_err(|_| UpdateError::InvalidSignature)
}

/// Validate manifest fields, including canonical asset names/URLs tied to the
/// manifest version and tag. Never trusts paths or URLs from the caller.
pub fn validate_manifest(manifest: &UpdateManifest) -> Result<(), UpdateError> {
    if manifest.schema_version != UPDATE_SCHEMA_VERSION {
        return Err(UpdateError::UnsupportedSchema(manifest.schema_version));
    }
    parse_semver(&manifest.version)?;
    if manifest.tag != format!("v{}", manifest.version) {
        return Err(UpdateError::VersionMismatch(format!(
            "标签 {} 与版本 {} 不一致",
            manifest.tag, manifest.version
        )));
    }
    DateTime::parse_from_rfc3339(&manifest.published_at)
        .map_err(|_| UpdateError::MalformedManifest("publishedAt 不是 RFC 3339 时间".into()))?;
    if manifest.notes.chars().count() > MAX_NOTES_CHARS {
        return Err(UpdateError::MalformedManifest(format!(
            "更新说明超过 {MAX_NOTES_CHARS} 字符上限"
        )));
    }
    if manifest.assets.is_empty() || manifest.assets.len() > 4 {
        return Err(UpdateError::MalformedManifest(
            "资产列表数量应为 1–4".into(),
        ));
    }
    let installer_name = expected_installer_name(&manifest.version);
    let mut nsis_count = 0usize;
    let mut seen_names = std::collections::BTreeSet::new();
    for asset in &manifest.assets {
        if !seen_names.insert(asset.name.as_str()) {
            return Err(UpdateError::MalformedManifest(format!(
                "资产重复：{}",
                asset.name
            )));
        }
        if asset.size == 0 {
            return Err(UpdateError::UnsupportedAsset(format!(
                "{} 大小必须大于 0",
                asset.name
            )));
        }
        if asset.size > MAX_UPDATE_PACKAGE_BYTES {
            return Err(UpdateError::PackageTooLarge(asset.size));
        }
        if !is_lower_hex_64(&asset.sha256) {
            return Err(UpdateError::MalformedManifest(format!(
                "{} 的 sha256 必须是 64 位小写十六进制",
                asset.name
            )));
        }
        match asset.kind {
            UpdateAssetKind::Nsis => {
                nsis_count += 1;
                if asset.name != installer_name {
                    return Err(UpdateError::VersionMismatch(format!(
                        "安装包名 {} 与版本 {} 不匹配（期望 {installer_name}）",
                        asset.name, manifest.version
                    )));
                }
            }
            UpdateAssetKind::Portable => {
                if asset.name != "flowdesk-desktop.exe" {
                    return Err(UpdateError::UnsupportedAsset(format!(
                        "便携版文件名无效：{}",
                        asset.name
                    )));
                }
            }
        }
        if asset.url != expected_asset_url(&manifest.tag, &asset.name) {
            return Err(UpdateError::UnsupportedAsset(format!(
                "{} 的下载地址不是受信任的 GitHub Release 地址",
                asset.name
            )));
        }
    }
    if nsis_count != 1 {
        return Err(UpdateError::UnsupportedAsset(format!(
            "必须恰好包含一个 NSIS 安装包资产，实际 {nsis_count} 个"
        )));
    }
    Ok(())
}

pub fn parse_manifest(manifest_bytes: &[u8]) -> Result<UpdateManifest, UpdateError> {
    let manifest: UpdateManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|error| UpdateError::MalformedManifest(error.to_string()))?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Verify the signature first, then parse and validate the manifest.
pub fn verify_signed_manifest(
    manifest_bytes: &[u8],
    signature_text: &str,
    public_key_b64: &str,
) -> Result<UpdateManifest, UpdateError> {
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(UpdateError::MalformedManifest("更新清单过大".into()));
    }
    verify_manifest_signature(manifest_bytes, signature_text, public_key_b64)?;
    parse_manifest(manifest_bytes)
}

pub fn select_installer(manifest: &UpdateManifest) -> Result<&UpdateAsset, UpdateError> {
    manifest
        .assets
        .iter()
        .find(|asset| asset.kind == UpdateAssetKind::Nsis)
        .ok_or_else(|| UpdateError::UnsupportedAsset("缺少 NSIS 安装包资产".into()))
}

/// Compare with the running version. Same version means up to date; lower
/// versions are rejected as downgrades (allow_downgrades=false).
pub fn select_update(
    current_version: &str,
    manifest: &UpdateManifest,
) -> Result<UpdateDecision, UpdateError> {
    validate_manifest(manifest)?;
    let current = parse_semver(current_version)?;
    let offered = parse_semver(&manifest.version)?;
    match offered.cmp(&current) {
        Ordering::Less => Err(UpdateError::DowngradeRejected {
            current: current.to_string(),
            offered: offered.to_string(),
        }),
        Ordering::Equal => Ok(UpdateDecision::UpToDate {
            current: current.to_string(),
            latest: offered.to_string(),
        }),
        Ordering::Greater => {
            let installer = select_installer(manifest)?;
            Ok(UpdateDecision::Available(UpdateRelease {
                version: manifest.version.clone(),
                tag: manifest.tag.clone(),
                published_at: manifest.published_at.clone(),
                notes: manifest.notes.clone(),
                asset_name: installer.name.clone(),
                asset_url: installer.url.clone(),
                asset_size: installer.size,
                sha256: installer.sha256.clone(),
            }))
        }
    }
}

/// Parse the published `sha256sums.txt` and return the hash for one exact
/// basename. Malformed lines, duplicates and missing entries are rejected.
pub fn parse_sha256sums(text: &str, expected_name: &str) -> Result<String, UpdateError> {
    let mut found: Option<String> = None;
    let mut seen = std::collections::BTreeSet::new();
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let (hash, rest) = line.split_once(' ').ok_or_else(|| {
            UpdateError::ChecksumListInvalid(format!("第 {} 行缺少分隔符", index + 1))
        })?;
        let name = if let Some(name) = rest.strip_prefix(' ') {
            name
        } else if let Some(name) = rest.strip_prefix('*') {
            name
        } else {
            return Err(UpdateError::ChecksumListInvalid(format!(
                "第 {} 行校验和与文件名之间需要两个空格或空格加星号",
                index + 1
            )));
        };
        if !is_lower_hex_64(hash) {
            return Err(UpdateError::ChecksumListInvalid(format!(
                "第 {} 行校验和不是 64 位小写十六进制",
                index + 1
            )));
        }
        if name.is_empty()
            || name.contains('/')
            || name.contains('\\')
            || name.contains("..")
            || name.chars().any(char::is_whitespace)
        {
            return Err(UpdateError::ChecksumListInvalid(format!(
                "第 {} 行文件名无效",
                index + 1
            )));
        }
        if !seen.insert(name.to_string()) {
            return Err(UpdateError::ChecksumListInvalid(format!(
                "文件名重复：{name}"
            )));
        }
        if name == expected_name {
            found = Some(hash.to_string());
        }
    }
    found.ok_or_else(|| UpdateError::ChecksumListInvalid(format!("缺少 {expected_name} 的校验和")))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Network boundary used by the desktop layer and tests. Implementations must
/// enforce the byte caps and write downloads to `destination`.
pub trait UpdateFetcher {
    fn fetch(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String>;
    fn download(
        &mut self,
        url: &str,
        destination: &Path,
        max_bytes: u64,
    ) -> Result<u64, String>;
}

fn fetch_manifest(
    fetcher: &mut dyn UpdateFetcher,
    public_key_b64: &str,
) -> Result<(Vec<u8>, String, UpdateManifest), UpdateError> {
    let manifest_bytes = fetcher
        .fetch(UPDATE_MANIFEST_URL, MAX_MANIFEST_BYTES)
        .map_err(UpdateError::Network)?;
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(UpdateError::MalformedManifest("更新清单过大".into()));
    }
    let signature_bytes = fetcher
        .fetch(UPDATE_SIGNATURE_URL, MAX_SIGNATURE_BYTES)
        .map_err(UpdateError::Network)?;
    let signature_text = String::from_utf8(signature_bytes)
        .map_err(|_| UpdateError::InvalidSignature)?;
    let manifest = verify_signed_manifest(&manifest_bytes, &signature_text, public_key_b64)?;
    Ok((manifest_bytes, signature_text.trim().to_string(), manifest))
}

/// Fetch and verify the signed manifest, then compare its version to the
/// running version. Does not download the installer.
pub fn check_for_update(
    fetcher: &mut dyn UpdateFetcher,
    current_version: &str,
    public_key_b64: &str,
) -> Result<UpdateDecision, UpdateError> {
    let (_, _, manifest) = fetch_manifest(fetcher, public_key_b64)?;
    select_update(current_version, &manifest)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StagedUpdate {
    pub schema_version: u32,
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub asset_url: String,
    pub size: u64,
    pub sha256: String,
    pub manifest_json: String,
    pub signature: String,
    pub staged_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedUpdateInfo {
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub size: u64,
    pub sha256: String,
    pub staged_at: String,
}

impl StagedUpdate {
    pub fn info(&self) -> StagedUpdateInfo {
        StagedUpdateInfo {
            version: self.version.clone(),
            tag: self.tag.clone(),
            asset_name: self.asset_name.clone(),
            size: self.size,
            sha256: self.sha256.clone(),
            staged_at: self.staged_at.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadOutcome {
    UpToDate { latest: String },
    Staged(StagedUpdateInfo),
}

pub fn update_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(UPDATE_DIR)
}

pub fn staged_metadata_path(data_dir: &Path) -> PathBuf {
    update_dir(data_dir).join(STAGED_UPDATE_FILE)
}

pub fn staged_installer_path(data_dir: &Path, asset_name: &str) -> PathBuf {
    update_dir(data_dir).join(asset_name)
}

fn write_atomic_file(path: &Path, bytes: &[u8]) -> Result<(), UpdateError> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    };
    if let Err(error) = write() {
        let _ = fs::remove_file(&tmp);
        return Err(UpdateError::Io(error.to_string()));
    }
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(UpdateError::Io(error.to_string()));
    }
    Ok(())
}

pub fn load_staged_update(data_dir: &Path) -> Option<StagedUpdate> {
    let text = fs::read_to_string(staged_metadata_path(data_dir)).ok()?;
    let staged: StagedUpdate = serde_json::from_str(&text).ok()?;
    if staged.schema_version != UPDATE_SCHEMA_VERSION {
        return None;
    }
    Some(staged)
}

pub fn save_staged_update(data_dir: &Path, staged: &StagedUpdate) -> Result<(), UpdateError> {
    let bytes = serde_json::to_vec_pretty(staged)
        .map_err(|error| UpdateError::Io(error.to_string()))?;
    write_atomic_file(&staged_metadata_path(data_dir), &bytes)
}

fn clear_staged_files(data_dir: &Path, keep_file_name: Option<&str>) -> Result<(), UpdateError> {
    let metadata = staged_metadata_path(data_dir);
    if metadata.exists() {
        fs::remove_file(&metadata)?;
    }
    let dir = update_dir(data_dir);
    if dir.is_dir() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == STAGED_UPDATE_FILE
                || keep_file_name.is_some_and(|keep| name.to_string_lossy() == keep)
            {
                continue;
            }
            let path = entry.path();
            if path.is_file() {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

/// Remove staged metadata and installer files (for example after an
/// up-to-date check proves a previously staged package stale).
pub fn discard_staged_update(data_dir: &Path) -> Result<(), UpdateError> {
    clear_staged_files(data_dir, None)
}

/// Download and verify the signed release into the local staging area.
/// Signatures are verified before parsing and re-verified by the caller after
/// download via [`verify_staged_update`]; the release `sha256sums.txt` must
/// cross-check the signed manifest checksum.
pub fn download_update(
    data_dir: &Path,
    current_version: &str,
    fetcher: &mut dyn UpdateFetcher,
    public_key_b64: &str,
    captured_at: &str,
) -> Result<DownloadOutcome, UpdateError> {
    if data_dir.as_os_str().is_empty() {
        return Err(UpdateError::Io("数据目录为空".into()));
    }
    let (manifest_bytes, signature, manifest) = fetch_manifest(fetcher, public_key_b64)?;
    let release = match select_update(current_version, &manifest)? {
        UpdateDecision::UpToDate { latest, .. } => {
            clear_staged_files(data_dir, None)?;
            return Ok(DownloadOutcome::UpToDate { latest });
        }
        UpdateDecision::Available(release) => release,
    };
    let sums_bytes = fetcher
        .fetch(UPDATE_CHECKSUMS_URL, MAX_CHECKSUMS_BYTES)
        .map_err(UpdateError::Network)?;
    let sums_text = String::from_utf8(sums_bytes)
        .map_err(|_| UpdateError::ChecksumListInvalid("不是 UTF-8 文本".into()))?;
    let listed = parse_sha256sums(&sums_text, &release.asset_name)?;
    if listed != release.sha256 {
        return Err(UpdateError::ChecksumMismatch);
    }
    let dir = update_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let temp_name = format!("{}.part", release.asset_name);
    let temp_path = dir.join(&temp_name);
    let final_path = dir.join(&release.asset_name);
    let _ = fs::remove_file(&temp_path);
    let downloaded = match fetcher.download(
        &release.asset_url,
        &temp_path,
        MAX_UPDATE_PACKAGE_BYTES,
    ) {
        Ok(size) => size,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(UpdateError::Network(error));
        }
    };
    if downloaded > MAX_UPDATE_PACKAGE_BYTES {
        let _ = fs::remove_file(&temp_path);
        return Err(UpdateError::PackageTooLarge(downloaded));
    }
    if downloaded != release.asset_size {
        let _ = fs::remove_file(&temp_path);
        return Err(UpdateError::SizeMismatch {
            expected: release.asset_size,
            actual: downloaded,
        });
    }
    let digest = match sha256_file(&temp_path) {
        Ok(digest) => digest,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
    };
    if digest != release.sha256 || digest != listed {
        let _ = fs::remove_file(&temp_path);
        return Err(UpdateError::ChecksumMismatch);
    }
    let metadata_len = fs::metadata(&temp_path)?.len();
    if metadata_len != release.asset_size {
        let _ = fs::remove_file(&temp_path);
        return Err(UpdateError::SizeMismatch {
            expected: release.asset_size,
            actual: metadata_len,
        });
    }
    // Replace old staged files only after the new package fully verified.
    clear_staged_files(data_dir, Some(&temp_name))?;
    fs::rename(&temp_path, &final_path)?;
    let manifest_json = String::from_utf8(manifest_bytes)
        .map_err(|_| UpdateError::MalformedManifest("更新清单不是 UTF-8".into()))?;
    let staged = StagedUpdate {
        schema_version: UPDATE_SCHEMA_VERSION,
        version: release.version,
        tag: release.tag,
        asset_name: release.asset_name,
        asset_url: release.asset_url,
        size: release.asset_size,
        sha256: release.sha256,
        manifest_json,
        signature,
        staged_at: captured_at.to_string(),
    };
    save_staged_update(data_dir, &staged)?;
    Ok(DownloadOutcome::Staged(staged.info()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedStagedUpdate {
    pub info: StagedUpdateInfo,
    pub installer_path: PathBuf,
}

/// Re-verify everything on disk before the explicit install step: signature
/// over the stored manifest bytes, manifest schema/version/asset bindings,
/// downgrade/version check, installer size and SHA-256.
pub fn verify_staged_update(
    data_dir: &Path,
    staged: &StagedUpdate,
    current_version: &str,
    public_key_b64: &str,
) -> Result<VerifiedStagedUpdate, UpdateError> {
    if staged.schema_version != UPDATE_SCHEMA_VERSION {
        return Err(UpdateError::StagedInvalid("schema 版本不受支持".into()));
    }
    let manifest = verify_signed_manifest(
        staged.manifest_json.as_bytes(),
        &staged.signature,
        public_key_b64,
    )?;
    let release = match select_update(current_version, &manifest)? {
        UpdateDecision::UpToDate { .. } => {
            return Err(UpdateError::StagedInvalid(
                "已安装版本不低于待安装更新".into(),
            ));
        }
        UpdateDecision::Available(release) => release,
    };
    if staged.version != release.version
        || staged.tag != release.tag
        || staged.asset_name != release.asset_name
        || staged.asset_url != release.asset_url
        || staged.size != release.asset_size
        || staged.sha256 != release.sha256
    {
        return Err(UpdateError::StagedInvalid(
            "待安装元数据与签名清单不一致".into(),
        ));
    }
    let installer_path = staged_installer_path(data_dir, &staged.asset_name);
    let metadata = fs::metadata(&installer_path)
        .map_err(|_| UpdateError::StagedInvalid("待安装安装包不存在".into()))?;
    if !metadata.is_file() {
        return Err(UpdateError::StagedInvalid("待安装安装包不是文件".into()));
    }
    if metadata.len() != staged.size {
        return Err(UpdateError::SizeMismatch {
            expected: staged.size,
            actual: metadata.len(),
        });
    }
    let digest = sha256_file(&installer_path)
        .map_err(|_| UpdateError::StagedInvalid("无法读取待安装安装包".into()))?;
    if digest != staged.sha256 {
        return Err(UpdateError::ChecksumMismatch);
    }
    Ok(VerifiedStagedUpdate {
        info: staged.info(),
        installer_path,
    })
}

/// Return staged metadata for display only when its file exists with the
/// recorded size. Full re-verification runs before install.
pub fn staged_info_if_present(
    data_dir: &Path,
    current_version: &str,
) -> Option<StagedUpdateInfo> {
    let staged = load_staged_update(data_dir)?;
    parse_semver(&staged.version).ok()?;
    let current = parse_semver(current_version).ok()?;
    let offered = parse_semver(&staged.version).ok()?;
    if offered <= current {
        return None;
    }
    let path = staged_installer_path(data_dir, &staged.asset_name);
    let metadata = fs::metadata(path).ok()?;
    if metadata.is_file() && metadata.len() == staged.size {
        Some(staged.info())
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    Idle,
    Checking,
    Available,
    Downloading,
    Ready,
    UpToDate,
    Offline,
    Error,
}

impl Default for UpdatePhase {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current_version: String,
    pub phase: UpdatePhase,
    pub auto_check: bool,
    pub last_checked_at: String,
    pub last_checked_date: String,
    pub release: Option<UpdateRelease>,
    pub staged: Option<StagedUpdateInfo>,
    pub message: String,
    pub error_code: String,
}

impl Default for UpdateStatus {
    fn default() -> Self {
        Self {
            current_version: String::new(),
            phase: UpdatePhase::Idle,
            auto_check: false,
            last_checked_at: String::new(),
            last_checked_date: String::new(),
            release: None,
            staged: None,
            message: String::new(),
            error_code: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdateSettings {
    pub schema_version: u32,
    pub auto_check: bool,
    pub last_checked_date: String,
    pub last_checked_at: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            schema_version: UPDATE_SETTINGS_SCHEMA_VERSION,
            auto_check: false,
            last_checked_date: String::new(),
            last_checked_at: String::new(),
        }
    }
}

pub fn normalize_update_settings(settings: UpdateSettings) -> Result<UpdateSettings, UpdateError> {
    if settings.schema_version != 0 && settings.schema_version != UPDATE_SETTINGS_SCHEMA_VERSION {
        return Err(UpdateError::StagedInvalid(format!(
            "更新设置 schema 版本不受支持：{}",
            settings.schema_version
        )));
    }
    let last_date = if settings.last_checked_date.is_empty() {
        String::new()
    } else {
        parse_canonical_date(&settings.last_checked_date)
            .map(|date| date.format("%Y-%m-%d").to_string())
            .ok_or_else(|| UpdateError::StagedInvalid("lastCheckedDate 日期无效".into()))?
    };
    let last_at = if settings.last_checked_at.is_empty() {
        String::new()
    } else {
        DateTime::parse_from_rfc3339(&settings.last_checked_at)
            .map_err(|_| UpdateError::StagedInvalid("lastCheckedAt 时间无效".into()))?
            .to_rfc3339()
    };
    Ok(UpdateSettings {
        schema_version: UPDATE_SETTINGS_SCHEMA_VERSION,
        auto_check: settings.auto_check,
        last_checked_date: last_date,
        last_checked_at: last_at,
    })
}

pub fn load_update_settings(data_dir: &Path) -> UpdateSettings {
    if data_dir.as_os_str().is_empty() {
        return UpdateSettings::default();
    }
    let path = data_dir.join(UPDATE_SETTINGS_FILE);
    let Ok(text) = fs::read_to_string(path) else {
        return UpdateSettings::default();
    };
    serde_json::from_str::<UpdateSettings>(&text)
        .ok()
        .and_then(|settings| normalize_update_settings(settings).ok())
        .unwrap_or_default()
}

pub fn save_update_settings(
    data_dir: &Path,
    settings: UpdateSettings,
) -> Result<UpdateSettings, UpdateError> {
    if data_dir.as_os_str().is_empty() {
        return Err(UpdateError::Io("数据目录为空".into()));
    }
    let normalized = normalize_update_settings(settings)?;
    let bytes = serde_json::to_vec_pretty(&normalized)
        .map_err(|error| UpdateError::Io(error.to_string()))?;
    fs::create_dir_all(data_dir)?;
    write_atomic_file(&data_dir.join(UPDATE_SETTINGS_FILE), &bytes)?;
    Ok(normalized)
}

/// Automatic checks run at most once per local calendar day and are opt-in
/// (default off). Manual checks ignore this gate.
pub fn should_auto_check(settings: &UpdateSettings, today: &str) -> bool {
    settings.auto_check
        && parse_canonical_date(today).is_some()
        && settings.last_checked_date != today
}

/// Local calendar date and RFC 3339 timestamp for update checks. Tests inject
/// explicit clock values instead of calling this.
pub fn local_update_clock() -> (String, String) {
    let now = chrono::Local::now();
    (
        now.format("%Y-%m-%d").to_string(),
        now.to_rfc3339(),
    )
}

#[cfg(test)]
mod tests;
