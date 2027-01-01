use super::*;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "flowdesk-update-{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, AtomicOrdering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct TestSigner {
    public_b64: String,
    key_pair: Ed25519KeyPair,
}

impl TestSigner {
    fn new() -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let public_b64 = base64::engine::general_purpose::STANDARD
            .encode(key_pair.public_key().as_ref());
        Self {
            public_b64,
            key_pair,
        }
    }

    fn sign(&self, bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(self.key_pair.sign(bytes).as_ref())
    }
}

fn fake_installer_bytes(seed: u8) -> Vec<u8> {
    let mut bytes = b"MZ".to_vec();
    bytes.extend((0..2048u32).map(|i| (i as u8).wrapping_add(seed)));
    bytes
}

#[derive(Default)]
struct FakeFetcher {
    files: HashMap<String, Vec<u8>>,
    fetch_fail: bool,
    download_limit: Option<u64>,
    fetched: Vec<String>,
}

impl FakeFetcher {
    fn with_release(
        manifest_bytes: &[u8],
        signature: &str,
        installer: &[u8],
        sums: Option<&str>,
    ) -> Self {
        let mut files = HashMap::new();
        files.insert(UPDATE_MANIFEST_URL.to_string(), manifest_bytes.to_vec());
        files.insert(
            UPDATE_SIGNATURE_URL.to_string(),
            format!("{signature}\n").into_bytes(),
        );
        files.insert(
            "https://github.com/muutot/FlowDesk/releases/download/v4.2.0/FlowDesk_4.2.0_x64-setup.exe"
                .to_string(),
            installer.to_vec(),
        );
        if let Some(sums) = sums {
            files.insert(UPDATE_CHECKSUMS_URL.to_string(), sums.as_bytes().to_vec());
        }
        Self {
            files,
            ..Self::default()
        }
    }
}

impl UpdateFetcher for FakeFetcher {
    fn fetch(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.fetched.push(url.to_string());
        if self.fetch_fail {
            return Err("offline".into());
        }
        let bytes = self
            .files
            .get(url)
            .ok_or_else(|| format!("404 {url}"))?
            .clone();
        if bytes.len() > max_bytes {
            return Err("too large".into());
        }
        Ok(bytes)
    }

    fn download(
        &mut self,
        url: &str,
        destination: &Path,
        max_bytes: u64,
    ) -> Result<u64, String> {
        self.fetched.push(url.to_string());
        if self.fetch_fail {
            return Err("offline".into());
        }
        let bytes = self
            .files
            .get(url)
            .ok_or_else(|| format!("404 {url}"))?
            .clone();
        let limit = self.download_limit.unwrap_or(max_bytes);
        if bytes.len() as u64 > limit {
            return Err("too large".into());
        }
        fs::write(destination, &bytes).map_err(|error| error.to_string())?;
        Ok(bytes.len() as u64)
    }
}

struct Fixture {
    signer: TestSigner,
    manifest_bytes: Vec<u8>,
    signature: String,
    installer: Vec<u8>,
    sums: String,
}

fn build_fixture(
    version: &str,
    tag: &str,
    installer: Vec<u8>,
    mutate: impl FnOnce(&mut serde_json::Value),
) -> Fixture {
    let signer = TestSigner::new();
    let name = expected_installer_name(version);
    let sha = sha256_bytes(&installer);
    let sums = format!("{sha}  {name}\n");
    let mut manifest = serde_json::json!({
        "schemaVersion": 1,
        "version": version,
        "tag": tag,
        "publishedAt": "2027-01-02T03:00:00Z",
        "notes": "## 更新内容\n- 修复若干问题",
        "assets": [{
            "name": name,
            "url": expected_asset_url(tag, &name),
            "sha256": sha,
            "size": installer.len(),
            "kind": "nsis"
        }]
    });
    mutate(&mut manifest);
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();
    let signature = signer.sign(&manifest_bytes);
    Fixture {
        signer,
        manifest_bytes,
        signature,
        installer,
        sums,
    }
}

fn fixture_for(version: &str) -> Fixture {
    build_fixture(version, &format!("v{version}"), fake_installer_bytes(7), |_| {})
}

#[test]
fn semver_orders_release_prerelease_and_rejects_malformed_versions() {
    assert!(parse_semver("4.2.0").unwrap() > parse_semver("4.1.9").unwrap());
    assert!(parse_semver("4.2.0").unwrap() > parse_semver("4.2.0-rc.1").unwrap());
    assert!(parse_semver("4.2.0-rc.2").unwrap() < parse_semver("4.2.0-rc.10").unwrap());
    assert!(parse_semver("4.2.0-beta").unwrap() < parse_semver("4.2.0-rc").unwrap());
    assert!(parse_semver("4.2.0-1").unwrap() < parse_semver("4.2.0-alpha").unwrap());
    assert_eq!(parse_semver("4.2.0+build.5").unwrap().cmp(&parse_semver("4.2.0").unwrap()), Ordering::Equal);
    for bad in ["", "4.2", "4.2.0.1", "04.2.0", "4.2.0-", "4.2.0-01", "4.2.0+", "v4.2.0", "4.2.x"] {
        assert!(parse_semver(bad).is_err(), "should reject {bad}");
    }
}

#[test]
fn signature_is_checked_before_parsing_json() {
    let signer = TestSigner::new();
    let malformed = b"{not json";
    let signature = signer.sign(malformed);
    // A valid signature over malformed JSON reaches the parser error...
    let err = verify_signed_manifest(malformed, &signature, &signer.public_b64).unwrap_err();
    assert!(matches!(err, UpdateError::MalformedManifest(_)));
    // ...while an invalid signature is rejected before JSON is considered.
    let tampered = b"{not json ";
    let err = verify_signed_manifest(tampered, &signature, &signer.public_b64).unwrap_err();
    assert!(matches!(err, UpdateError::InvalidSignature));
    assert_eq!(err.code(), "signature_invalid");
    // Garbage signature/public key fail closed.
    assert!(matches!(
        verify_signed_manifest(malformed, "not-base64", &signer.public_b64),
        Err(UpdateError::InvalidSignature)
    ));
    assert!(matches!(
        verify_signed_manifest(malformed, &signature, "AAAA"),
        Err(UpdateError::InvalidPublicKey)
    ));
    let other = TestSigner::new();
    assert!(matches!(
        verify_signed_manifest(malformed, &signature, &other.public_b64),
        Err(UpdateError::InvalidSignature)
    ));
}

#[test]
fn manifest_validation_rejects_version_tag_name_url_and_schema_mismatches() {
    let fixture = fixture_for("4.2.0");
    let manifest = verify_signed_manifest(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.signer.public_b64,
    )
    .unwrap();
    assert_eq!(manifest.version, "4.2.0");

    let cases: Vec<(Box<dyn Fn(&mut serde_json::Value)>, &str)> = vec![
        (Box::new(|m| m["schemaVersion"] = serde_json::json!(2)), "schema_unsupported"),
        (Box::new(|m| m["tag"] = serde_json::json!("v4.2.1")), "version_mismatch"),
        (
            Box::new(|m| {
                m["assets"][0]["name"] = serde_json::json!("FlowDesk_4.2.1_x64-setup.exe");
                m["assets"][0]["url"] = serde_json::json!(expected_asset_url("v4.2.0", "FlowDesk_4.2.1_x64-setup.exe"));
            }),
            "version_mismatch",
        ),
        (
            Box::new(|m| m["assets"][0]["url"] = serde_json::json!("https://evil.example/FlowDesk_4.2.0_x64-setup.exe")),
            "asset_invalid",
        ),
        (
            Box::new(|m| m["assets"][0]["url"] = serde_json::json!("http://github.com/muutot/FlowDesk/releases/download/v4.2.0/FlowDesk_4.2.0_x64-setup.exe")),
            "asset_invalid",
        ),
        (
            Box::new(|m| m["assets"] = serde_json::json!([])),
            "manifest_invalid",
        ),
        (
            Box::new(|m| m["assets"][0]["kind"] = serde_json::json!("portable")),
            "asset_invalid",
        ),
        (
            Box::new(|m| m["assets"][0]["sha256"] = serde_json::json!("ABC")),
            "manifest_invalid",
        ),
        (
            Box::new(|m| m["publishedAt"] = serde_json::json!("yesterday")),
            "manifest_invalid",
        ),
    ];
    for (mutate, expected_code) in cases {
        let broken = build_fixture(
            "4.2.0",
            "v4.2.0",
            fake_installer_bytes(1),
            |manifest| mutate(manifest),
        );
        let error = verify_signed_manifest(
            &broken.manifest_bytes,
            &broken.signature,
            &broken.signer.public_b64,
        )
        .unwrap_err();
        assert_eq!(error.code(), expected_code, "{error}");
    }

    // Duplicate NSIS assets and unknown manifest fields are rejected.
    let duplicate = build_fixture("4.2.0", "v4.2.0", fake_installer_bytes(2), |m| {
        let second = m["assets"][0].clone();
        m["assets"].as_array_mut().unwrap().push(second);
    });
    assert!(matches!(
        verify_signed_manifest(
            &duplicate.manifest_bytes,
            &duplicate.signature,
            &duplicate.signer.public_b64
        ),
        Err(UpdateError::MalformedManifest(_))
    ));
    let unknown = build_fixture("4.2.0", "v4.2.0", fake_installer_bytes(2), |m| {
        m["extra"] = serde_json::json!(true);
    });
    assert!(matches!(
        verify_signed_manifest(
            &unknown.manifest_bytes,
            &unknown.signature,
            &unknown.signer.public_b64
        ),
        Err(UpdateError::MalformedManifest(_))
    ));
}

#[test]
fn oversized_package_and_downgrade_are_rejected() {
    let oversized = build_fixture("4.2.0", "v4.2.0", fake_installer_bytes(1), |m| {
        m["assets"][0]["size"] = serde_json::json!(MAX_UPDATE_PACKAGE_BYTES + 1);
    });
    let err = verify_signed_manifest(
        &oversized.manifest_bytes,
        &oversized.signature,
        &oversized.signer.public_b64,
    )
    .unwrap_err();
    assert!(matches!(err, UpdateError::PackageTooLarge(_)));
    assert_eq!(err.code(), "package_too_large");

    let newer = fixture_for("4.2.0");
    let manifest = verify_signed_manifest(
        &newer.manifest_bytes,
        &newer.signature,
        &newer.signer.public_b64,
    )
    .unwrap();
    assert!(matches!(
        select_update("4.2.0", &manifest).unwrap(),
        UpdateDecision::UpToDate { .. }
    ));
    assert!(matches!(
        select_update("4.2.1", &manifest).unwrap_err(),
        UpdateError::DowngradeRejected { .. }
    ));
    let err = select_update("4.3.0", &manifest).unwrap_err();
    assert!(matches!(err, UpdateError::DowngradeRejected { .. }));
    assert_eq!(err.code(), "downgrade_rejected");
    assert!(matches!(
        select_update("4.1.0", &manifest).unwrap(),
        UpdateDecision::Available(release) if release.version == "4.2.0"
    ));
}

#[test]
fn checksum_list_requires_exact_matching_basename_and_hash() {
    let hash = "a".repeat(64);
    let text = format!(
        "{}  flowdesk-desktop.exe\n{hash}  FlowDesk_4.2.0_x64-setup.exe\n",
        "b".repeat(64)
    );
    assert_eq!(
        parse_sha256sums(&text, "FlowDesk_4.2.0_x64-setup.exe").unwrap(),
        hash
    );
    assert_eq!(
        parse_sha256sums(
            &format!("{hash} *FlowDesk_4.2.0_x64-setup.exe\r\n"),
            "FlowDesk_4.2.0_x64-setup.exe"
        )
        .unwrap(),
        hash
    );
    for bad in [
        format!("{hash} flowdesk.exe\n"),
        format!("{}  flowdesk.exe\n", "A".repeat(64)),
        format!("{hash}  ../flowdesk.exe\n"),
        format!("{hash}  flowdesk.exe\n{hash}  flowdesk.exe\n"),
        format!("{hash}  other.exe\n"),
        "garbage\n".to_string(),
    ] {
        assert!(
            parse_sha256sums(&bad, "flowdesk.exe").is_err(),
            "should reject {bad:?}"
        );
    }
}

#[test]
fn offline_check_is_silent_error_and_never_touches_disk() {
    let fixture = fixture_for("4.2.0");
    let mut fetcher = FakeFetcher {
        fetch_fail: true,
        ..FakeFetcher::default()
    };
    let result = check_for_update(&mut fetcher, "4.1.0", &fixture.signer.public_b64);
    let err = result.unwrap_err();
    assert_eq!(err.code(), "offline");
    assert!(matches!(err, UpdateError::Network(_)));
}

#[test]
fn check_update_reports_available_and_up_to_date() {
    let fixture = fixture_for("4.2.0");
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.installer,
        Some(&fixture.sums),
    );
    let decision = check_for_update(&mut fetcher, "4.1.0", &fixture.signer.public_b64).unwrap();
    match decision {
        UpdateDecision::Available(release) => {
            assert_eq!(release.version, "4.2.0");
            assert_eq!(release.asset_name, "FlowDesk_4.2.0_x64-setup.exe");
            assert_eq!(release.sha256, sha256_bytes(&fixture.installer));
            assert!(release.notes.contains("修复若干问题"));
        }
        other => panic!("unexpected decision {other:?}"),
    }
    assert!(matches!(
        check_for_update(&mut fetcher, "4.2.0", &fixture.signer.public_b64).unwrap(),
        UpdateDecision::UpToDate { .. }
    ));
    assert_eq!(fetcher.fetched.len(), 4);
}

#[test]
fn download_stages_verified_installer_and_reverifies_on_disk() {
    let fixture = fixture_for("4.2.0");
    let data_dir = temp_dir("stage");
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.installer,
        Some(&fixture.sums),
    );
    let outcome = download_update(
        &data_dir,
        "4.1.0",
        &mut fetcher,
        &fixture.signer.public_b64,
        "2027-01-02T04:00:00+08:00",
    )
    .unwrap();
    let DownloadOutcome::Staged(info) = outcome else {
        panic!("expected staged update");
    };
    assert_eq!(info.version, "4.2.0");
    assert_eq!(info.size, fixture.installer.len() as u64);
    let metadata = staged_metadata_path(&data_dir);
    assert!(metadata.is_file());
    assert!(!update_dir(&data_dir).join("FlowDesk_4.2.0_x64-setup.exe.part").exists());
    let staged = load_staged_update(&data_dir).unwrap();
    let verified = verify_staged_update(
        &data_dir,
        &staged,
        "4.1.0",
        &fixture.signer.public_b64,
    )
    .unwrap();
    assert_eq!(verified.info.version, "4.2.0");
    assert!(verified.installer_path.is_file());
    // Re-running check/download when already on the manifest version clears
    // stale staged files instead of leaving an installable downgrade/equal.
    let outcome = download_update(
        &data_dir,
        "4.2.0",
        &mut fetcher,
        &fixture.signer.public_b64,
        "2027-01-02T04:05:00+08:00",
    )
    .unwrap();
    assert!(matches!(outcome, DownloadOutcome::UpToDate { .. }));
    assert!(!metadata.exists());
    assert!(staged_info_if_present(&data_dir, "4.1.0").is_none());
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn download_rejects_checksum_mismatch_sha_mismatch_size_and_tampered_stage() {
    let fixture = fixture_for("4.2.0");
    let installer_sha = sha256_bytes(&fixture.installer);

    // sha256sums.txt disagrees with the signed manifest.
    let data_dir = temp_dir("bad-sums");
    let bad_sums = format!("{}  FlowDesk_4.2.0_x64-setup.exe\n", "c".repeat(64));
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.installer,
        Some(&bad_sums),
    );
    let err = download_update(&data_dir, "4.1.0", &mut fetcher, &fixture.signer.public_b64, "t")
        .unwrap_err();
    assert!(matches!(err, UpdateError::ChecksumMismatch));
    assert!(!staged_metadata_path(&data_dir).exists());
    assert!(fs::read_dir(update_dir(&data_dir)).map(|mut d| d.next().is_none()).unwrap_or(true));

    // Tampered bytes with matching declared size fail the SHA-256 check.
    let mut tampered = fixture.installer.clone();
    tampered[10] ^= 0xff;
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &tampered,
        Some(&fixture.sums),
    );
    let err = download_update(&data_dir, "4.1.0", &mut fetcher, &fixture.signer.public_b64, "t")
        .unwrap_err();
    assert!(matches!(err, UpdateError::ChecksumMismatch));
    assert!(fs::read_dir(update_dir(&data_dir)).unwrap().next().is_none());

    // Download size disagrees with the signed manifest size.
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.installer,
        Some(&fixture.sums),
    );
    fetcher.download_limit = Some(fixture.installer.len() as u64 - 1);
    let err = download_update(&data_dir, "4.1.0", &mut fetcher, &fixture.signer.public_b64, "t")
        .unwrap_err();
    assert!(matches!(err, UpdateError::Network(_)));
    assert!(fs::read_dir(update_dir(&data_dir)).unwrap().next().is_none());

    // Valid stage, then tamper the staged installer on disk: install-time
    // re-verification rejects it. Also reject a stale staged version no longer
    // newer than the running version.
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.installer,
        Some(&fixture.sums),
    );
    download_update(&data_dir, "4.1.0", &mut fetcher, &fixture.signer.public_b64, "t").unwrap();
    let staged = load_staged_update(&data_dir).unwrap();
    assert_eq!(staged.sha256, installer_sha);
    let path = staged_installer_path(&data_dir, &staged.asset_name);
    let mut bytes = fs::read(&path).unwrap();
    bytes[0] = b'X';
    fs::write(&path, bytes).unwrap();
    let err = verify_staged_update(&data_dir, &staged, "4.1.0", &fixture.signer.public_b64)
        .unwrap_err();
    assert!(matches!(err, UpdateError::ChecksumMismatch));
    let err = verify_staged_update(&data_dir, &staged, "4.2.0", &fixture.signer.public_b64)
        .unwrap_err();
    assert!(matches!(err, UpdateError::StagedInvalid(_)));
    // Wrong key cannot validate the stored manifest either.
    let other = TestSigner::new();
    let err = verify_staged_update(&data_dir, &staged, "4.1.0", &other.public_b64).unwrap_err();
    assert!(matches!(err, UpdateError::InvalidSignature));
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn staged_metadata_tampering_is_rejected_even_with_valid_manifest_signature() {
    let fixture = fixture_for("4.2.0");
    let data_dir = temp_dir("tamper-meta");
    let mut fetcher = FakeFetcher::with_release(
        &fixture.manifest_bytes,
        &fixture.signature,
        &fixture.installer,
        Some(&fixture.sums),
    );
    download_update(&data_dir, "4.1.0", &mut fetcher, &fixture.signer.public_b64, "t").unwrap();
    let mut staged = load_staged_update(&data_dir).unwrap();
    staged.sha256 = "d".repeat(64);
    let err = verify_staged_update(&data_dir, &staged, "4.1.0", &fixture.signer.public_b64)
        .unwrap_err();
    assert!(matches!(err, UpdateError::StagedInvalid(_)));
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn settings_default_off_daily_gate_atomic_save_and_corrupt_fallback() {
    let dir = temp_dir("settings");
    assert!(!UpdateSettings::default().auto_check);
    let mut settings = load_update_settings(&dir);
    assert_eq!(settings, UpdateSettings::default());
    assert!(!should_auto_check(&settings, "2027-01-02"));
    settings.auto_check = true;
    assert!(should_auto_check(&settings, "2027-01-02"));
    let saved = save_update_settings(
        &dir,
        UpdateSettings {
            schema_version: 0,
            auto_check: true,
            last_checked_date: "2027-01-02".into(),
            last_checked_at: "2027-01-02T04:00:00+08:00".into(),
        },
    )
    .unwrap();
    assert_eq!(saved.schema_version, UPDATE_SETTINGS_SCHEMA_VERSION);
    assert!(dir.join(UPDATE_SETTINGS_FILE).is_file());
    assert!(!dir.join("update-settings.json.tmp").exists());
    let loaded = load_update_settings(&dir);
    assert!(loaded.auto_check);
    assert_eq!(loaded.last_checked_date, "2027-01-02");
    assert!(!should_auto_check(&loaded, "2027-01-02"));
    assert!(should_auto_check(&loaded, "2027-01-03"));
    assert!(save_update_settings(
        &dir,
        UpdateSettings {
            last_checked_date: "2027-02-30".into(),
            ..UpdateSettings::default()
        }
    )
    .is_err());
    fs::write(dir.join(UPDATE_SETTINGS_FILE), b"{broken").unwrap();
    assert_eq!(load_update_settings(&dir), UpdateSettings::default());
    let _ = fs::remove_dir_all(&dir);
}
