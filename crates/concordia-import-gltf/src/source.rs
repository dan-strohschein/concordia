//! Buffer and image bytes: GLB blob, data URIs or files next to the source.

use base64::Engine as _;

/// Bytes of every buffer, by index.
pub(crate) fn buffers(
    gltf: &gltf::Gltf,
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, concordia_assets::AssetError>,
) -> Result<Vec<Vec<u8>>, String> {
    gltf.document
        .buffers()
        .map(|buffer| match buffer.source() {
            gltf::buffer::Source::Bin => gltf
                .blob
                .clone()
                .ok_or_else(|| "GLB has no binary chunk".to_owned()),
            gltf::buffer::Source::Uri(uri) => uri_bytes(uri, read_relative),
        })
        .collect()
}

/// The relative files a glTF's buffers and images name (percent-decoded, in order, each once):
/// `data:` URIs, URLs with a scheme and absolute paths are not files beside it. A file that
/// doesn't parse names none (its import reports why).
pub(crate) fn external_files(bytes: &[u8]) -> Vec<String> {
    let Ok(gltf) = gltf::Gltf::from_slice_without_validation(bytes) else {
        return Vec::new();
    };
    let buffers = gltf.document.buffers().filter_map(|b| match b.source() {
        gltf::buffer::Source::Uri(uri) => Some(uri),
        gltf::buffer::Source::Bin => None,
    });
    let images = gltf.document.images().filter_map(|i| match i.source() {
        gltf::image::Source::Uri { uri, .. } => Some(uri),
        gltf::image::Source::View { .. } => None,
    });
    let mut out: Vec<String> = Vec::new();
    for uri in buffers.chain(images).filter(|u| is_file_uri(u)) {
        let name = percent_decode(uri);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// A URI naming a file relative to the glTF (no scheme, not rooted).
fn is_file_uri(uri: &str) -> bool {
    let scheme = uri.split_once(':').is_some_and(|(s, _)| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    !uri.is_empty() && !scheme && !uri.starts_with('/')
}

/// Bytes of a `data:` URI or a relative file.
pub(crate) fn uri_bytes(
    uri: &str,
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, concordia_assets::AssetError>,
) -> Result<Vec<u8>, String> {
    match uri.strip_prefix("data:") {
        Some(rest) => {
            let (_, data) = rest
                .split_once(";base64,")
                .ok_or_else(|| format!("unsupported data URI {}…", &uri[..uri.len().min(40)]))?;
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| format!("base64: {e}"))
        }
        None => read_relative(&percent_decode(uri)).map_err(|e| e.to_string()),
    }
}

fn percent_decode(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], bytes.get(i + 1..i + 3)) {
            (b'%', Some(hex)) => {
                match u8::from_str_radix(std::str::from_utf8(hex).unwrap_or("zz"), 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            (b, _) => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
