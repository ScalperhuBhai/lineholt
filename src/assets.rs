use axum::{
    body::Bytes,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, io, path::Path};

pub struct Asset {
    data: Bytes,
    mime: &'static str,
    etag: HeaderValue,
}
pub type Assets = HashMap<String, Asset>;

fn mime(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()? {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "geojson" => "application/geo+json",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "txt" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

pub fn load(root: &Path) -> io::Result<Assets> {
    fn collect(root: &Path, dir: &Path, out: &mut Assets, size: &mut u64) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                continue;
            }
            let p = entry.path();
            let ty = entry.file_type()?;
            if ty.is_dir() {
                collect(root, &p, out, size)?;
                continue;
            }
            if !ty.is_file() {
                continue;
            }
            let Some(content_type) = mime(&p) else {
                continue;
            };
            *size += entry.metadata()?.len();
            if *size > 64 * 1024 * 1024 || out.len() >= 256 {
                return Err(io::Error::other("Web artifact exceeds its size limit"));
            }
            let bytes = fs::read(&p)?;
            let etag = format!("\"{}\"", hex::encode(Sha256::digest(&bytes)))
                .parse()
                .expect("hex ETag");
            let key = format!(
                "/{}",
                p.strip_prefix(root)
                    .expect("descendant of web directory")
                    .display()
            );
            out.insert(
                key,
                Asset {
                    data: bytes.into(),
                    mime: content_type,
                    etag,
                },
            );
        }
        Ok(())
    }
    let mut out = Assets::new();
    collect(root, root, &mut out, &mut 0)?;
    if !out.contains_key("/index.html") {
        return Err(io::Error::other("Web artifact is missing index.html"));
    }
    Ok(out)
}
pub fn serve(assets: &Assets, path: &str, headers: &HeaderMap) -> Response {
    let name = if path == "/" { "/index.html" } else { path };
    let Some(asset) = assets.get(name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = if headers.get(header::IF_NONE_MATCH) == Some(&asset.etag) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        asset.data.clone().into_response()
    };
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(asset.mime));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert(header::ETAG, asset.etag.clone());
    response
}
