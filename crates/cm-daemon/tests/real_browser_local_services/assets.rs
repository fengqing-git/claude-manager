use std::fs;
use std::io::Read;
use std::path::Path;

use cm_model::Profile;
use cm_platform::Paths;
use cm_platform::code_signature::SigningIdentity;
use cm_vm::image::{ImageCache, ImageSource};
use serde_json::{Value, json};
use sha2::{Digest, Sha512};

use super::config::{Result, Seed, canonical, ensure};

const RAW_SHA512: &str = "51dcc0ecddc2c6625f69cd6ede21e77addcf884b4a688fde01423b77e6fd4bb9c5319d6f98d238449acac8c2287ecfb1a22c1df2d5a2f509c69cbb09b39a47d1";

fn hash512(path: &Path) -> Result<String> {
    let mut source = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hash = Sha512::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let read = source
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub async fn verify(seed: &Seed) -> Result<Value> {
    let seed = seed.clone();
    tokio::task::spawn_blocking(move || verify_blocking(&seed))
        .await
        .map_err(|error| format!("asset worker: {error}"))?
}

fn verify_blocking(seed: &Seed) -> Result<Value> {
    for asset in [
        &seed.test_program,
        &seed.helper,
        &seed.core_manifest,
        &seed.mcp_manifest,
        &seed.hmr_archive,
    ] {
        asset.verify()?;
    }
    let program = canonical(&std::env::current_exe().map_err(|error| error.to_string())?)?;
    ensure(
        program == canonical(&seed.test_program.path)?,
        "test program is not the reviewed binary",
    )?;
    let programs = program.parent().ok_or("fixture program has no parent")?;
    let contents = programs.parent().ok_or("fixture App has no Contents")?;
    let app = contents.parent().ok_or("fixture App is missing")?;
    ensure(
        programs.file_name().is_some_and(|name| name == "MacOS")
            && contents.file_name().is_some_and(|name| name == "Contents")
            && app.extension().is_some_and(|extension| extension == "app")
            && !app.starts_with("/Applications")
            && !app.starts_with("/System"),
        "requires a private signed test App",
    )?;
    let resources = contents.join("Resources");
    ensure(
        canonical(&programs.join("cm-vmhelper"))? == canonical(&seed.helper.path)?
            && canonical(
                &resources.join("browser/Chromium.app/Contents/Resources/cm-browser-manifest.json"),
            )? == canonical(&seed.core_manifest.path)?
            && canonical(&resources.join("mcp/chrome-devtools/manifest.json"))?
                == canonical(&seed.mcp_manifest.path)?
            && canonical(&resources.join("linux-packages"))? == canonical(&seed.offline_packages)?,
        "reviewed assets do not match the actual installed-resource lookup",
    )?;
    let signer = SigningIdentity::current().map_err(|error| error.to_string())?;
    for path in [
        app.to_owned(),
        seed.helper.path.clone(),
        programs.join("cm-browser-launcher"),
        resources.join("browser/Chromium.app"),
        resources.join("mcp/chrome-devtools/node"),
    ] {
        signer
            .verify(&path)
            .map_err(|error| format!("fixture signing identity: {error}"))?;
    }
    let manifest: Value = serde_json::from_slice(
        &fs::read(&seed.core_manifest.path).map_err(|error| error.to_string())?,
    )
    .map_err(|error| error.to_string())?;
    ensure(
        manifest["local_services_gate"] == 1
            && manifest["devtools_ipc"] == 1
            && manifest["gate_build"] == false,
        "fixture requires the real production local-service gate",
    )?;
    cm_instance::OfflinePackages::in_directory(&seed.offline_packages)
        .map_err(|error| error.to_string())?;
    let pins: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/linux-packages/arm64.json"
    )))
    .map_err(|error| error.to_string())?;
    for pin in pins["packages"].as_array().ok_or("package pins missing")? {
        let path = seed
            .offline_packages
            .join(pin["file"].as_str().ok_or("package filename missing")?);
        ensure(
            pin["sha256"] == super::config::digest(&path)?,
            "offline package checksum differs from its compiled pin",
        )?;
    }
    Ok(
        json!({"test_sha256":seed.test_program.sha256,"helper_sha256":seed.helper.sha256,
        "core_manifest_sha256":seed.core_manifest.sha256,"mcp_manifest_sha256":seed.mcp_manifest.sha256,
        "hmr_archive_sha256":seed.hmr_archive.sha256,"app_signatures_verified":true,
        "fixed_public_debian_base_sha512":RAW_SHA512,"profile":Profile::Dev}),
    )
}

pub async fn clone_base(seed: &Seed, paths: &Paths) -> Result<Value> {
    let seed = seed.clone();
    let paths = paths.clone();
    tokio::task::spawn_blocking(move || {
        let cache = ImageCache::new(
            seed.base_components.clone(),
            seed.root.join("unused-downloads"),
            ImageSource::default(),
        )
        .map_err(|error| error.to_string())?;
        let image = cache
            .current()
            .map_err(|error| error.to_string())?
            .ok_or("public image cache is empty")?;
        ensure(
            image.version == "20261001-2618"
                && image.disk_size == 3_221_225_472
                && hash512(&image.disk)? == RAW_SHA512,
            "unexpected public Debian base",
        )?;
        let metadata = fs::read(
            image
                .disk
                .parent()
                .ok_or("base parent missing")?
                .join("image.json"),
        )
        .map_err(|error| error.to_string())?;
        let info: Value = serde_json::from_slice(&metadata).map_err(|error| error.to_string())?;
        ensure(
            info["raw_checksum_verified"] == true && info["raw_sha512"] == RAW_SHA512,
            "public base metadata differs",
        )?;
        let target = paths.components_dir().join("linux").join(&image.version);
        fs::create_dir_all(&target).map_err(|error| error.to_string())?;
        cm_vm::disk::create_instance_disk(&image.disk, &target.join("disk.raw"), image.disk_size)
            .map_err(|error| error.to_string())?;
        ensure(
            hash512(&target.join("disk.raw"))? == RAW_SHA512 && hash512(&image.disk)? == RAW_SHA512,
            "base changed while cloning the private cache",
        )?;
        fs::write(target.join("image.json"), metadata).map_err(|error| error.to_string())?;
        fs::write(paths.components_dir().join("linux/current"), &image.version)
            .map_err(|error| error.to_string())?;
        Ok(json!({"version":image.version,"sha512":RAW_SHA512,"source_unchanged":true}))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[test]
fn the_public_disk_checksum_uses_exact_lowercase_sha512() {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), b"abc").unwrap();
    assert_eq!(
        hash512(file.path()).unwrap(),
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    );
}
