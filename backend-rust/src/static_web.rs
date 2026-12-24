//! Serve an explicitly configured, bounded static Next export. The snapshot is
//! built at startup; requests never read a caller-controlled filesystem path.
//! The operator must supply a dedicated, trusted, read-only export directory.
use anyhow::{bail, Context, Result};
use axum::{
    body::{Body, Bytes},
    http::{header, Method, StatusCode},
    response::{IntoResponse, Response},
};
use std::{collections::HashMap, fs, io::Read, path::Path};

const MAX_ASSET: u64 = 16 * 1024 * 1024;
const MAX_TOTAL: usize = 64 * 1024 * 1024;
const MAX_FILES: usize = 4096;

#[derive(Clone)]
struct Asset {
    bytes: Bytes,
    mime: &'static str,
    immutable: bool,
}
pub struct StaticWeb {
    assets: HashMap<String, Asset>,
    total: usize,
    scripts: Vec<String>,
}

impl StaticWeb {
    pub fn load(root: &Path) -> Result<Self> {
        let root = root.canonicalize().context("Static export directory unavailable")?;
        if !root.is_dir() { bail!("Static export must be a directory"); }
        let mut web = Self { assets: HashMap::new(), total: 0, scripts: vec![] };
        // Do not serve arbitrary files at the root (including configuration,
        // database or credentials accidentally placed alongside an export).
        for name in ["index.html", "index.txt", "404.html", "404.txt",
                     "favicon.ico", "icon-16x16.png", "icon-32x32.png"] {
            let path = root.join(name);
            if let Ok(metadata) = fs::symlink_metadata(&path) {
                if metadata.is_file() && !metadata.file_type().is_symlink() {
                    web.add(&root, &path, &format!("/{name}"), false)?;
                }
            }
        }
        if !web.assets.contains_key("/index.html") {
            bail!("Static export is missing regular index.html");
        }
        let next = root.join("_next").join("static");
        // The separate parent test prevents traversing a linked _next dir.
        let parent = root.join("_next");
        if fs::symlink_metadata(parent).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            && fs::symlink_metadata(&next).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink()) {
            web.walk(&root, &next, "/_next/static", 0)?;
        }
        Ok(web)
    }

    fn walk(&mut self, root: &Path, dir: &Path, prefix: &str, depth: usize) -> Result<()> {
        if depth > 10 { bail!("Static export nesting exceeds limit"); }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with('.') || name.is_empty() || !name.bytes().all(|c|
                c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'+' | b'@')) {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() { continue; }
            let url = format!("{prefix}/{name}");
            if kind.is_dir() {
                self.walk(root, &entry.path(), &url, depth + 1)?;
            } else if kind.is_file() {
                self.add(root, &entry.path(), &url, true)?;
            }
        }
        Ok(())
    }

    fn add(&mut self, root: &Path, path: &Path, url: &str, immutable: bool) -> Result<()> {
        let Some(mime) = content_type(path) else { return Ok(()) };
        let canonical = path.canonicalize()?;
        if !canonical.starts_with(root) { bail!("Static asset outside export directory"); }
        let file = fs::File::open(canonical)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_ASSET { bail!("Invalid or oversized static asset"); }
        let mut data = Vec::with_capacity(meta.len() as usize);
        file.take(MAX_ASSET + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_ASSET || self.assets.len() >= MAX_FILES
            || self.total.saturating_add(data.len()) > MAX_TOTAL {
            bail!("Static export exceeds resource limits");
        }
        if mime.starts_with("text/html;") {
            self.scripts.extend(inline_script_hashes(&data)?);
            self.scripts.sort();self.scripts.dedup();
        }
        self.total += data.len();
        self.assets.insert(url.to_owned(), Asset { bytes: Bytes::from(data), mime, immutable });
        Ok(())
    }

    pub fn content_security_policy(&self, origins:&[String])->Result<axum::http::HeaderValue> {
        let mut sockets=Vec::new();
        for origin in origins {
            let Ok(url)=reqwest::Url::parse(origin) else{continue};
            if url.origin().ascii_serialization()!=*origin || !matches!(url.scheme(),"http"|"https"){continue}
            let ws=if url.scheme()=="http"{"ws"}else{"wss"};
            sockets.push(format!("{ws}://{}",origin.split_once("://").expect("valid origin").1));
        }
        let scripts=self.scripts.iter().map(|s|format!(" '{s}'")).collect::<String>();
        let connect=sockets.iter().map(|s|format!(" {s}")).collect::<String>();
        // React inline style properties and xterm-created styles require
        // inline styles; inline *scripts* are exact trusted content hashes.
        Ok(axum::http::HeaderValue::from_str(&format!("default-src 'self'; script-src 'self'{scripts}; script-src-attr 'none'; style-src 'self' 'unsafe-inline'; connect-src 'self'{connect}; img-src 'self' data: blob:; font-src 'self' data:; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; form-action 'none'; base-uri 'none'"))?)
    }

    pub fn response(&self, method: &Method, path: &str) -> Response {
        if !matches!(*method, Method::GET | Method::HEAD) {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        let path = if path == "/" { "/index.html" } else { path };
        let Some(asset) = self.assets.get(path) else { return StatusCode::NOT_FOUND.into_response() };
        let body = if *method == Method::HEAD { Body::empty() } else { Body::from(asset.bytes.clone()) };
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, asset.mime)
            .header(header::CONTENT_LENGTH, asset.bytes.len())
            .header(header::CACHE_CONTROL, if asset.immutable { "public,max-age=31536000,immutable" } else { "no-cache" })
            .header("x-content-type-options", "nosniff")
            .header("x-frame-options", "DENY")
            .header("referrer-policy", "no-referrer")
            .body(body)
            .expect("static response metadata is validated")
    }
}
/// Next static export emits literal lowercase script tags. Refuse malformed
/// markup and hash exact parser text (HTML CRLF normalization). No runtime
/// or request content may alter the approved hashes.
fn inline_script_hashes(bytes:&[u8])->Result<Vec<String>>{
    use sha2::{Sha256,Digest};
    use base64::{Engine as _,engine::general_purpose::STANDARD};
    let html=std::str::from_utf8(bytes)?.replace("\r\n","\n").replace('\r',"\n");
    let lower=html.to_ascii_lowercase();
    let mut pos=0;let mut result=Vec::new();
    while let Some(offset)=lower[pos..].find("<script"){
        let start=pos+offset;
        if !lower.as_bytes().get(start+7).is_some_and(|b|b.is_ascii_whitespace()||*b==b'>'){pos=start+7;continue}
        let mut quote=None;let mut end=None;
        for (index,b) in html.as_bytes().iter().enumerate().skip(start+7){
            if let Some(q)=quote{if *b==q{quote=None}}
            else if matches!(*b,b'\''|b'"'){quote=Some(*b)}
            else if *b==b'>'{end=Some(index);break}
        }
        let end=end.context("Malformed static script tag")?;
        let content=end+1;
        let close=lower[content..].find("</script>").context("Unclosed static script tag")?+content;
        if close>content {
            if result.len()>=128{bail!("Static inline script count exceeds bound")}
            result.push(format!("sha256-{}",STANDARD.encode(Sha256::digest(&html.as_bytes()[content..close]))));
        }
        pos=close+9;
    }
    Ok(result)
}
fn content_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()? {
        "html" => Some("text/html; charset=utf-8"),
        "txt" => Some("text/plain; charset=utf-8"),
        "js" => Some("application/javascript; charset=utf-8"),
        "css" => Some("text/css; charset=utf-8"),
        "json" => Some("application/json"),
        "wasm" => Some("application/wasm"),
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        "ico" => Some("image/x-icon"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "avif" => Some("image/avif"),
        "woff" => Some("font/woff"),
        "woff2" => Some("font/woff2"),
        "ttf" => Some("font/ttf"),
        _ => None,
    }
}
