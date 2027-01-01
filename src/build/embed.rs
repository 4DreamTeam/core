use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Manifest {
    format_version: u32,
    profile: String,
    http_api_version: u32,
    files: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset {
    path: String,
    sha256: String,
}

pub fn run() -> Result<()> {
    let input = match env::var("FOURDT_UI_DIR") {
        Ok(path) => path,
        Err(env::VarError::NotPresent) => "../ui/dist/standalone".to_owned(),
        Err(_) => bail!("FOURDT_UI_DIR must be valid Unicode"),
    };
    ensure!(
        !input.trim().is_empty() && !input.contains(['\n', '\r']),
        "invalid FOURDT_UI_DIR {input:?}"
    );
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(input);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    embed(&root, &out).with_context(|| format!("Standalone bundle {}", root.display()))
}

fn mime(path: &str) -> Result<&'static str> {
    Ok(match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("txt") => "text/plain",
        Some("html") => "text/html; charset=utf-8",
        _ => bail!("unsupported file type {path:?}"),
    })
}

fn validate_path(path: &str) -> Result<()> {
    if matches!(path, "index.html" | "licenses.txt") {
        return Ok(());
    }
    let Some(("assets" | "brand", name)) = path.split_once('/') else {
        bail!("invalid asset path {path:?}");
    };
    let stem = name.split('.').next().unwrap().to_ascii_uppercase();
    ensure!(
        !stem.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit()),
        "invalid asset path {path:?}"
    );
    Ok(())
}

// Inventory the actual directory entries before opening any bundle files.
// Never use a manifest string to locate a file on disk.
fn inventory(root: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut files = BTreeMap::new();
    let mut names = BTreeSet::new();
    for prefix in ["", "assets/", "brand/"] {
        let dir = root.join(prefix.trim_end_matches('/'));
        for entry in
            fs::read_dir(&dir).with_context(|| format!("read directory {}", dir.display()))?
        {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|n| anyhow::anyhow!("invalid file name {n:?}"))?;
            let path = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                ensure!(
                    entry.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
                    "symlink or reparse point {path:?}"
                );
            }
            ensure!(!kind.is_symlink(), "symlink {path:?}");
            if matches!(path.as_str(), "assets" | "brand") {
                ensure!(kind.is_dir(), "expected directory {path:?}");
                continue;
            }
            ensure!(kind.is_file(), "expected regular file {path:?}");
            if path != "manifest.json" {
                validate_path(&path)?;
                mime(&path)?;
            }
            ensure!(
                names.insert(path.to_ascii_lowercase()),
                "ambiguous path {path:?}"
            );
            files.insert(path, entry.path());
        }
    }
    Ok(files)
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest> {
    // Serde structs also accept positional arrays. Require JSON objects and
    // deserialize the original bytes so duplicate keys remain detectable.
    let json: serde_json::Value = serde_json::from_slice(bytes)?;
    ensure!(json.is_object(), "expected an object");
    if let Some(files) = json["files"].as_array() {
        for (i, entry) in files.iter().enumerate() {
            ensure!(entry.is_object(), "files[{i}] must be an object");
        }
    }
    Ok(serde_json::from_slice(bytes)?)
}

// Read one attribute of a generated start tag, including boolean attributes.
fn attribute<'a>(input: &mut &'a str) -> Result<(&'a str, &'a str)> {
    let end = input
        .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/'))
        .unwrap_or(input.len());
    ensure!(end > 0, "index.html: invalid attribute");
    let name = &input[..end];
    *input = input[end..].trim_ascii_start();
    let Some(value) = input.strip_prefix('=') else {
        return Ok((name, ""));
    };
    let value = value.trim_ascii_start();
    if let Some(quote @ ('\'' | '"')) = value.chars().next() {
        let (value, rest) = value[1..]
            .split_once(quote)
            .context("index.html: unclosed attribute")?;
        *input = rest;
        Ok((name, value))
    } else {
        let end = value
            .find(|c: char| c == '>' || c.is_ascii_whitespace())
            .unwrap_or(value.len());
        *input = &value[end..];
        Ok((name, &value[..end]))
    }
}

fn check_references(mut html: &str, hashes: &BTreeMap<String, String>) -> Result<()> {
    // Only inspect direct references in the entry page. Skip comments and raw text.
    let mut raw = None;
    while let Some((_, tail)) = html.split_once('<') {
        html = tail;
        let tag = tail
            .split(|c: char| c == '>' || c.is_ascii_whitespace())
            .next()
            .unwrap();
        if let Some(name) = raw {
            if tag
                .strip_prefix('/')
                .is_some_and(|end| end.eq_ignore_ascii_case(name))
            {
                raw = None;
            }
            continue;
        }
        if let Some(comment) = tail.strip_prefix("!--") {
            html = comment
                .split_once("-->")
                .context("index.html: unclosed comment")?
                .1;
            continue;
        }
        if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let tag_name = tag.to_ascii_lowercase();
        if matches!(tag_name.as_str(), "script" | "style" | "title" | "textarea") {
            raw = Some(tag);
        }
        html = &tail[tag.len()..];
        let mut target = None;
        let mut stylesheet = false;
        loop {
            html = html.trim_ascii_start();
            if html.is_empty() || html.starts_with('>') || html.starts_with("/>") {
                break;
            }
            let (name, value) = attribute(&mut html)?;
            match (tag_name.as_str(), name.to_ascii_lowercase().as_str()) {
                ("script", "src") | ("link", "href") => target = Some(value.trim_ascii()),
                ("link", "rel") => {
                    stylesheet = value
                        .split_ascii_whitespace()
                        .any(|rel| rel.eq_ignore_ascii_case("stylesheet"))
                }
                _ => {}
            }
        }
        let Some(url) = target else { continue };
        let path = url.split(['?', '#']).next().unwrap();
        if path.starts_with("//") || path.split('/').next().unwrap().contains(':') {
            continue;
        }
        if tag_name == "script" || stylesheet || path.ends_with(".css") || path.ends_with(".js") {
            let key = path
                .strip_prefix('/')
                .or_else(|| path.strip_prefix("./"))
                .unwrap_or(path);
            ensure!(
                hashes.contains_key(key),
                "index.html: missing local resource {url:?}"
            );
        }
    }
    Ok(())
}

fn embed(root: &Path, out: &Path) -> Result<()> {
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = inventory(root)?;
    let manifest = files
        .remove("manifest.json")
        .context("missing manifest.json")?;
    let bytes = fs::read(manifest).context("read manifest.json")?;
    let manifest = parse_manifest(&bytes).context("invalid manifest.json")?;
    ensure!(
        manifest.format_version == 1,
        "manifest.json: expected formatVersion 1, got {}",
        manifest.format_version
    );
    ensure!(
        manifest.profile == "standalone",
        "manifest.json: expected profile standalone, got {:?}",
        manifest.profile
    );
    ensure!(
        manifest.http_api_version == 1,
        "manifest.json: expected httpApiVersion 1, got {}",
        manifest.http_api_version
    );
    let mut hashes = BTreeMap::new();
    for asset in manifest.files {
        validate_path(&asset.path).context("manifest.json")?;
        ensure!(
            hashes.insert(asset.path.clone(), asset.sha256).is_none(),
            "manifest.json: duplicate {:?}",
            asset.path
        );
    }
    for required in [
        "index.html",
        "licenses.txt",
        "brand/icon.svg",
        "brand/logo.svg",
    ] {
        ensure!(files.contains_key(required), "missing {required}");
    }
    for path in hashes.keys() {
        ensure!(
            files.contains_key(path),
            "manifest.json: missing file {path:?}"
        );
    }
    let mut rows = Vec::new();
    for (i, (path, file)) in files.into_iter().enumerate() {
        let expected = hashes
            .get(&path)
            .with_context(|| format!("manifest.json: unlisted file {path:?}"))?;
        let bytes = fs::read(file).with_context(|| format!("read {path:?}"))?;
        ensure!(
            *expected == hex::encode(Sha256::digest(&bytes)),
            "manifest.json: SHA-256 mismatch for {path:?}"
        );
        if path == "index.html" {
            let html = std::str::from_utf8(&bytes).context("invalid UTF-8 in index.html")?;
            ensure!(
                html.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '-' | '_'))
                    .any(|word| word == "4dt-standalone-v1"),
                "index.html: missing 4dt-standalone-v1 marker"
            );
            check_references(html, &hashes)?;
        }
        // Give rustc exactly the verified bytes, even if the input changes later.
        let staged = format!("asset-{i}");
        fs::write(out.join(&staged), bytes)?;
        let mime = mime(&path)?;
        rows.push(format!(
            r#"("/{path}",include_bytes!("{staged}") as &[u8],"{mime}")"#
        ));
    }
    fs::write(out.join("ui.rs"), format!("&[{}]", rows.join(",\n")))?;
    Ok(())
}
