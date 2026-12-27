//! Lightweight OpenGraph (`og:image`, `og:title`) and favicon fetcher for clipboard links.
//! Uses native Windows WinHTTP (Schannel TLS + automatic system proxy) or system `curl` on non-Windows.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use image::imageops::FilterType;

#[derive(Clone, Debug, Default)]
pub struct OpenGraphResult {
    pub title: Option<String>,
    pub og_image_path: Option<String>,
    pub favicon_path: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct ParsedMeta {
    title: Option<String>,
    og_image: Option<String>,
    favicon: Option<String>,
}

/// Lightweight UTF-8 GET helper reusing Atlas's native HTTP client (WinHTTP on Windows, `curl` elsewhere).
pub fn fetch_http_json_text(url: &str, max_bytes: usize) -> Option<String> {
    let (bytes, _) = fetch_http_bytes(url, "application/json,text/plain,*/*;q=0.8", max_bytes)?;
    String::from_utf8(bytes).ok()
}

/// Lightweight binary image GET helper reusing Atlas's native HTTP client.
pub fn fetch_http_image_bytes(url: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let (bytes, _) = fetch_http_bytes(
        url,
        "image/png,image/webp,image/jpeg,image/*,*/*;q=0.8",
        max_bytes,
    )?;
    Some(bytes)
}

/// Fetches OpenGraph metadata, OG preview image, and favicon for `url`, caching PNGs under `cache_dir`.
pub fn fetch_link_metadata(url: &str, cache_dir: &Path) -> OpenGraphResult {
    let _ = fs::create_dir_all(cache_dir);
    let hash = hash_url(url);
    let og_file = cache_dir.join(format!("{hash:016x}_og_hd.png"));
    let fav_file = cache_dir.join(format!("{hash:016x}_fav_hd.png"));

    let mut parsed = ParsedMeta::default();
    if let Some((bytes, _ctype)) = fetch_http_bytes(
        url,
        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        196 * 1024,
    ) {
        let html = String::from_utf8_lossy(&bytes);
        parsed = parse_html_metadata(&html, url);
    }

    // Fetch & cache OpenGraph image at full HD resolution (no blurry downscale!)
    let og_image_path = parsed.og_image.as_deref().and_then(|img_url| {
        let (bytes, ctype) =
            fetch_http_bytes(img_url, "image/webp,image/png,image/jpeg,image/*,*/*;q=0.8", 8 * 1024 * 1024)?;
        decode_and_save_png(&bytes, ctype.as_deref(), 1440, 900, &og_file)
            .then(|| og_file.to_string_lossy().into_owned())
    });

    // Fetch & cache favicon (page icon -> /favicon.ico -> Google s2 favicons fallback)
    let mut fav_candidates: Vec<String> = Vec::new();
    if let Some(f) = parsed.favicon {
        fav_candidates.push(f);
    }
    if let Some(origin) = extract_origin(url) {
        fav_candidates.push(format!("{origin}/favicon.ico"));
    }
    if let Some(host) = extract_host(url) {
        fav_candidates.push(format!("https://www.google.com/s2/favicons?domain={host}&sz=64"));
    }

    let mut favicon_path = None;
    for cand in fav_candidates {
        if let Some((bytes, ctype)) =
            fetch_http_bytes(&cand, "image/png,image/x-icon,image/svg+xml,image/*,*/*;q=0.8", 512 * 1024)
            && decode_and_save_png(&bytes, ctype.as_deref(), 64, 64, &fav_file)
        {
            favicon_path = Some(fav_file.to_string_lossy().into_owned());
            break;
        }
    }

    OpenGraphResult {
        title: parsed.title,
        og_image_path,
        favicon_path,
    }
}

fn hash_url(url: &str) -> u64 {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    h.finish()
}

fn decode_and_save_png(
    bytes: &[u8],
    content_type: Option<&str>,
    max_w: u32,
    max_h: u32,
    dest: &PathBuf,
) -> bool {
    let looks_svg = content_type
        .map(|c| c.to_ascii_lowercase().contains("svg"))
        .unwrap_or(false)
        || bytes.starts_with(b"<svg")
        || bytes
            .get(..256)
            .and_then(|s| std::str::from_utf8(s).ok())
            .is_some_and(|s| s.contains("<svg"));

    if looks_svg
        && let Some((w, h, rgba)) = rasterize_svg(bytes, max_w, max_h)
        && let Some(img) = image::RgbaImage::from_raw(w, h, rgba)
    {
        return img.save(dest).is_ok();
    }

    if let Ok(img) = image::load_from_memory(bytes) {
        let resized = if img.width() > max_w || img.height() > max_h {
            img.resize(max_w, max_h, FilterType::Lanczos3)
        } else {
            img
        };
        return resized.to_rgba8().save(dest).is_ok();
    }
    false
}

fn rasterize_svg(data: &[u8], max_w: u32, max_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let sz = tree.size();
    let sw = sz.width().max(1.0);
    let sh = sz.height().max(1.0);
    let scale = (max_w as f32 / sw).min(max_h as f32 / sh);
    let pw = (sw * scale).round().clamp(16.0, max_w as f32) as u32;
    let ph = (sh * scale).round().clamp(16.0, max_h as f32) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    let tf = resvg::tiny_skia::Transform::from_scale(pw as f32 / sw, ph as f32 / sh);
    resvg::render(&tree, tf, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a > 0 && a < 255 {
            px[0] = ((px[0] as u32 * 255) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255) / a).min(255) as u8;
        }
    }
    Some((pw, ph, rgba))
}

#[cfg(windows)]
fn fetch_http_bytes(url: &str, accept: &str, max_bytes: usize) -> Option<(Vec<u8>, Option<String>)> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
        WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_CONTENT_TYPE,
        WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
        WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts,
    };
    use windows::core::{PCWSTR, PWSTR};

    struct HandleGuard(*mut core::ffi::c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    let url_wide: Vec<u16> = OsStr::new(url).encode_wide().collect();
    let mut host_buf = vec![0u16; 256];
    let mut path_buf = vec![0u16; 2048];
    let mut extra_buf = vec![0u16; 2048];
    let mut comps = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: PWSTR(host_buf.as_mut_ptr()),
        dwHostNameLength: host_buf.len() as u32,
        lpszUrlPath: PWSTR(path_buf.as_mut_ptr()),
        dwUrlPathLength: path_buf.len() as u32,
        lpszExtraInfo: PWSTR(extra_buf.as_mut_ptr()),
        dwExtraInfoLength: extra_buf.len() as u32,
        ..Default::default()
    };

    unsafe {
        if WinHttpCrackUrl(&url_wide, 0, &mut comps).is_err() {
            return None;
        }
        let host = String::from_utf16_lossy(&host_buf[..comps.dwHostNameLength as usize]);
        let mut path = String::from_utf16_lossy(&path_buf[..comps.dwUrlPathLength as usize]);
        let extra = String::from_utf16_lossy(&extra_buf[..comps.dwExtraInfoLength as usize]);
        if path.is_empty() {
            path.push('/');
        }
        path.push_str(&extra);
        let is_https = comps.nScheme == windows::Win32::Networking::WinHttp::WINHTTP_INTERNET_SCHEME(2); // INTERNET_SCHEME_HTTPS

        let ua = to_wide(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        );
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let _g_session = HandleGuard(h_session);
        let _ = WinHttpSetTimeouts(h_session, 4000, 5000, 5000, 7000);

        let host_w = to_wide(&host);
        let h_connect = WinHttpConnect(h_session, PCWSTR(host_w.as_ptr()), comps.nPort, 0);
        if h_connect.is_null() {
            return None;
        }
        let _g_connect = HandleGuard(h_connect);

        let verb_w = to_wide("GET");
        let path_w = to_wide(&path);
        let flags = if is_https { WINHTTP_FLAG_SECURE } else { windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let h_req = WinHttpOpenRequest(
            h_connect,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            return None;
        }
        let _g_req = HandleGuard(h_req);

        let hdrs_w: Vec<u16> = OsStr::new(&format!("Accept: {accept}\r\nAccept-Language: en-US,en;q=0.9\r\n"))
            .encode_wide()
            .collect();
        let _ = WinHttpAddRequestHeaders(
            h_req,
            &hdrs_w,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        );

        if WinHttpSendRequest(h_req, None, None, 0, 0, 0).is_err() {
            return None;
        }
        if WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_err() {
            return None;
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .is_err()
            || !(200..300).contains(&status)
        {
            return None;
        }

        let mut ct_buf = vec![0u16; 128];
        let mut ct_bytes = (ct_buf.len() * 2) as u32;
        let content_type = if WinHttpQueryHeaders(
            h_req,
            WINHTTP_QUERY_CONTENT_TYPE,
            PCWSTR::null(),
            Some(ct_buf.as_mut_ptr() as *mut _),
            &mut ct_bytes,
            std::ptr::null_mut(),
        )
        .is_ok()
        {
            let chars = (ct_bytes as usize / 2).min(ct_buf.len());
            Some(String::from_utf16_lossy(&ct_buf[..chars]))
        } else {
            None
        };

        let mut out = Vec::new();
        while out.len() < max_bytes {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                break;
            }
            let to_read = (avail as usize).min(max_bytes - out.len()).min(16384);
            let old_len = out.len();
            out.resize(old_len + to_read, 0);
            let mut read: u32 = 0;
            if WinHttpReadData(
                h_req,
                out[old_len..].as_mut_ptr() as *mut _,
                to_read as u32,
                &mut read,
            )
            .is_err()
                || read == 0
            {
                out.truncate(old_len);
                break;
            }
            out.truncate(old_len + read as usize);
        }

        if out.is_empty() {
            None
        } else {
            Some((out, content_type))
        }
    }
}

#[cfg(not(windows))]
const MAX_HEADER_BYTES: usize = 64 * 1024;
#[cfg(not(windows))]
const MAX_HEADER_BLOCKS: usize = 16;

#[cfg(not(windows))]
fn fetch_http_bytes(url: &str, accept: &str, max_bytes: usize) -> Option<(Vec<u8>, Option<String>)> {
    use std::io::BufReader;
    use std::process::{Command, Stdio};

    if max_bytes == 0 || (!url.starts_with("http://") && !url.starts_with("https://")) {
        return None;
    }

    let mut cmd = Command::new("curl");
    cmd.args([
        "-fsSL",
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
        "--max-time",
        "8",
        "--connect-timeout",
        "4",
        "--max-redirs",
        "10",
        "-A",
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
        "-H",
        &format!("Accept: {accept}"),
        "-H",
        "Accept-Language: en-US,en;q=0.9",
        "-D",
        "-",
        "--",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());

    let mut child = cmd.spawn().ok()?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };

    let mut reader = BufReader::new(stdout);
    let parsed = read_curl_response(&mut reader, max_bytes);
    drop(reader);

    let Some((body, content_type, truncated)) = parsed else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };

    if truncated {
        let _ = child.kill();
        let _ = child.wait();
    } else {
        let status = child.wait().ok()?;
        if !status.success() {
            return None;
        }
    }

    if body.is_empty() {
        None
    } else {
        Some((body, content_type))
    }
}

/// Parses one or more HTTP response header blocks from `curl -L -D -`, skipping
/// `1xx`, proxy `200 Connection established`, and `3xx` redirect headers so the
/// final response's `Content-Type` is returned alongside up to `max_bytes` of body.
/// Returns `(body, content_type, hit_max_bytes)`.
#[cfg(not(windows))]
fn read_curl_response<R: std::io::BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Option<(Vec<u8>, Option<String>, bool)> {
    let mut final_content_type = None;
    let mut got_final_headers = false;
    let mut line_buf = Vec::new();

    for _ in 0..MAX_HEADER_BLOCKS {
        let mut header_bytes = 0usize;
        let first_len = read_header_line(reader, &mut line_buf, MAX_HEADER_BYTES)?;
        header_bytes += first_len;
        let status_line = String::from_utf8_lossy(&line_buf);
        let (status, reason) = parse_http_status_line(status_line.trim_end_matches(['\r', '\n']))?;
        let is_proxy_tunnel =
            status == 200 && reason.trim().eq_ignore_ascii_case("connection established");

        let mut content_type = None;
        let mut has_location = false;
        loop {
            let remaining = MAX_HEADER_BYTES.checked_sub(header_bytes)?;
            let n = read_header_line(reader, &mut line_buf, remaining)?;
            header_bytes += n;
            let line = String::from_utf8_lossy(&line_buf);
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((name, val)) = trimmed.split_once(':') {
                let name = name.trim();
                let val = val.trim();
                if name.eq_ignore_ascii_case("content-type") && !val.is_empty() {
                    content_type = Some(val.to_string());
                } else if name.eq_ignore_ascii_case("location") && !val.is_empty() {
                    has_location = true;
                }
            }
        }

        let is_redirect = matches!(status, 301 | 302 | 303 | 307 | 308) && has_location;
        if (100..200).contains(&status) || is_proxy_tunnel || is_redirect {
            continue;
        }
        if !(200..300).contains(&status) {
            return None;
        }
        final_content_type = content_type;
        got_final_headers = true;
        break;
    }

    if !got_final_headers {
        return None;
    }

    let mut body = Vec::new();
    let mut chunk = [0u8; 16384];
    let mut hit_limit = false;
    while body.len() < max_bytes {
        let to_read = (max_bytes - body.len()).min(chunk.len());
        match reader.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                body.extend_from_slice(&chunk[..n]);
                if body.len() == max_bytes {
                    hit_limit = true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }

    Some((body, final_content_type, hit_limit))
}

#[cfg(not(windows))]
fn read_header_line<R: std::io::BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_len: usize,
) -> Option<usize> {
    use std::io::{BufRead, Read};

    buf.clear();
    let n = reader
        .by_ref()
        .take((max_len as u64).saturating_add(1))
        .read_until(b'\n', buf)
        .ok()?;
    if n == 0 || n > max_len {
        return None;
    }
    Some(n)
}

#[cfg(not(windows))]
fn parse_http_status_line(line: &str) -> Option<(u16, &str)> {
    let rest = line.strip_prefix("HTTP/")?;
    let after_ver = rest.find(|c: char| c.is_ascii_whitespace())?;
    let tail = rest[after_ver..].trim_start();
    let (code_str, reason) = match tail.find(|c: char| c.is_ascii_whitespace()) {
        Some(idx) => (&tail[..idx], tail[idx..].trim_start()),
        None => (tail, ""),
    };
    let status = code_str.parse::<u16>().ok()?;
    Some((status, reason))
}

fn parse_html_metadata(html: &str, base_url: &str) -> ParsedMeta {
    let mut out = ParsedMeta::default();
    let mut twitter_image: Option<String> = None;
    let mut twitter_title: Option<String> = None;
    let mut html_title: Option<String> = None;
    let mut best_icon_score = 0u8;

    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let Some(lt_rel) = bytes[i..].iter().position(|&b| b == b'<') else {
            break;
        };
        let start = i + lt_rel;
        let Some(gt_rel) = bytes[start..].iter().position(|&b| b == b'>') else {
            break;
        };
        let end = start + gt_rel;
        let tag = &html[start + 1..end];
        let trimmed = tag.trim_start();
        let lower_prefix: String = trimmed
            .chars()
            .take(12)
            .map(|c| c.to_ascii_lowercase())
            .collect();

        if lower_prefix.starts_with("meta")
            && trimmed
                .as_bytes()
                .get(4)
                .is_some_and(|b| b.is_ascii_whitespace())
        {
            let prop = extract_attr(trimmed, "property")
                .or_else(|| extract_attr(trimmed, "name"))
                .map(|s| s.to_ascii_lowercase());
            let content = extract_attr(trimmed, "content").map(|s| decode_html_entities(&s));
            if let (Some(k), Some(v)) = (prop, content)
                && !v.trim().is_empty()
            {
                match k.as_str() {
                    "og:image" | "og:image:secure_url" if out.og_image.is_none() => {
                        out.og_image = resolve_url(base_url, v.trim());
                    }
                    "twitter:image" | "twitter:image:src" if twitter_image.is_none() => {
                        twitter_image = resolve_url(base_url, v.trim());
                    }
                    "og:title" if out.title.is_none() => {
                        out.title = Some(v.trim().to_string());
                    }
                    "twitter:title" if twitter_title.is_none() => {
                        twitter_title = Some(v.trim().to_string());
                    }
                    _ => {}
                }
            }
        } else if lower_prefix.starts_with("link")
            && trimmed
                .as_bytes()
                .get(4)
                .is_some_and(|b| b.is_ascii_whitespace())
        {
            if let (Some(rel), Some(href)) = (extract_attr(trimmed, "rel"), extract_attr(trimmed, "href")) {
                let rel_l = rel.to_ascii_lowercase();
                let score = if rel_l.contains("apple-touch-icon") {
                    3
                } else if rel_l == "icon" || rel_l.contains("shortcut icon") {
                    2
                } else if rel_l.contains("icon") {
                    1
                } else {
                    0
                };
                if score > best_icon_score
                    && let Some(resolved) = resolve_url(base_url, decode_html_entities(&href).trim())
                {
                    best_icon_score = score;
                    out.favicon = Some(resolved);
                }
            }
        } else if lower_prefix.starts_with("title")
            && html_title.is_none()
            && trimmed
                .as_bytes()
                .get(5)
                .is_none_or(|b| b.is_ascii_whitespace())
        {
            let rest = &html[end + 1..];
            let lower_rest = rest.to_ascii_lowercase();
            if let Some(close_pos) = lower_rest.find("</title") {
                let raw = rest[..close_pos].trim();
                if !raw.is_empty() {
                    html_title = Some(decode_html_entities(raw));
                }
            }
        } else if lower_prefix.starts_with("/head") {
            break;
        }

        i = end + 1;
    }

    if out.og_image.is_none() {
        out.og_image = twitter_image;
    }
    if out.title.is_none() {
        out.title = twitter_title.or(html_title);
    }
    out
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut search_from = 0;
    while let Some(pos) = lower[search_from..].find(&needle) {
        let abs = search_from + pos;
        let boundary_ok = abs == 0
            || tag.as_bytes()[abs - 1].is_ascii_whitespace()
            || tag.as_bytes()[abs - 1] == b'/';
        if boundary_ok {
            let val_start = abs + needle.len();
            let rest = &tag[val_start..];
            if let Some(stripped) = rest.strip_prefix('"') {
                let end = stripped.find('"')?;
                return Some(stripped[..end].to_string());
            } else if let Some(stripped) = rest.strip_prefix('\'') {
                let end = stripped.find('\'')?;
                return Some(stripped[..end].to_string());
            } else {
                let end = rest
                    .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
                    .unwrap_or(rest.len());
                return Some(rest[..end].to_string());
            }
        }
        search_from = abs + needle.len();
    }
    None
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

fn extract_origin(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let after = &url[scheme_end + 3..];
    let host_end = after.find('/').unwrap_or(after.len());
    Some(url[..scheme_end + 3 + host_end].to_string())
}

fn extract_host(url: &str) -> Option<String> {
    let scheme_end = url.find("://")?;
    let after = &url[scheme_end + 3..];
    let host_port = after.split('/').next()?;
    let host = host_port.split(':').next()?;
    if host.is_empty() { None } else { Some(host.to_string()) }
}

fn resolve_url(base: &str, href: &str) -> Option<String> {
    let h = href.trim();
    if h.is_empty() || h.starts_with("data:") || h.starts_with("javascript:") {
        return None;
    }
    if h.starts_with("http://") || h.starts_with("https://") {
        return Some(h.to_string());
    }
    if h.starts_with("//") {
        let scheme = base.split("://").next().unwrap_or("https");
        return Some(format!("{scheme}:{h}"));
    }
    let origin = extract_origin(base)?;
    if h.starts_with('/') {
        return Some(format!("{origin}{h}"));
    }
    let dir = base.rsplit_once('/').map(|(d, _)| d).unwrap_or(&origin);
    Some(format!("{dir}/{h}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_opengraph_and_favicon() {
        let html = r#"<!doctype html><html><head>
            <title>Fallback Title</title>
            <meta property="og:title" content="boykopovar/AnyPS5 &amp; Tools">
            <meta property="og:image" content="https://opengraph.githubassets.com/1/boykopovar/AnyPS5">
            <link rel="icon" href="/favicon.svg">
        </head><body></body></html>"#;
        let meta = parse_html_metadata(html, "https://github.com/boykopovar/AnyPS5");
        assert_eq!(meta.title.as_deref(), Some("boykopovar/AnyPS5 & Tools"));
        assert_eq!(
            meta.og_image.as_deref(),
            Some("https://opengraph.githubassets.com/1/boykopovar/AnyPS5")
        );
        assert_eq!(meta.favicon.as_deref(), Some("https://github.com/favicon.svg"));
    }

    #[test]
    fn resolves_relative_and_protocol_urls() {
        assert_eq!(
            resolve_url("https://example.com/a/b", "//cdn.example.com/og.png").as_deref(),
            Some("https://cdn.example.com/og.png")
        );
        assert_eq!(
            resolve_url("https://example.com/a/b", "/og.png").as_deref(),
            Some("https://example.com/og.png")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn parses_curl_redirects_and_final_content_type() {
        let raw = concat!(
            "HTTP/1.1 301 Moved Permanently\r\n",
            "Content-Type: text/html\r\n",
            "Location: https://example.com/next\r\n",
            "\r\n",
            "HTTP/1.1 302 Found\r\n",
            "Content-Type: text/plain\r\n",
            "Location: https://cdn.example.com/img\r\n",
            "\r\n",
            "HTTP/2 200\r\n",
            "content-type: image/png; charset=binary\r\n",
            "\r\n",
            "PNGDATA"
        );
        let mut cursor = std::io::Cursor::new(raw.as_bytes());
        let (body, ctype, hit_limit) = read_curl_response(&mut cursor, 64).unwrap();
        assert_eq!(body, b"PNGDATA");
        assert_eq!(ctype.as_deref(), Some("image/png; charset=binary"));
        assert!(!hit_limit);
    }

    #[cfg(not(windows))]
    #[test]
    fn does_not_leak_redirect_content_type() {
        let raw = concat!(
            "HTTP/1.1 301 Moved Permanently\r\n",
            "Content-Type: text/html\r\n",
            "Location: https://example.com/raw\r\n",
            "\r\n",
            "HTTP/2 200\r\n",
            "content-length: 3\r\n",
            "\r\n",
            "abc"
        );
        let mut cursor = std::io::Cursor::new(raw.as_bytes());
        let (body, ctype, hit_limit) = read_curl_response(&mut cursor, 64).unwrap();
        assert_eq!(body, b"abc");
        assert_eq!(ctype, None);
        assert!(!hit_limit);
    }

    #[cfg(not(windows))]
    #[test]
    fn skips_proxy_tunnel_and_continue_headers() {
        let raw = concat!(
            "HTTP/1.1 200 Connection established\r\n",
            "\r\n",
            "HTTP/1.1 100 Continue\r\n",
            "\r\n",
            "HTTP/2 200\r\n",
            "content-type: application/json\r\n",
            "\r\n",
            "{\"ok\":true}"
        );
        let mut cursor = std::io::Cursor::new(raw.as_bytes());
        let (body, ctype, hit_limit) = read_curl_response(&mut cursor, 64).unwrap();
        assert_eq!(body, br#"{"ok":true}"#);
        assert_eq!(ctype.as_deref(), Some("application/json"));
        assert!(!hit_limit);
    }

    #[cfg(not(windows))]
    #[test]
    fn enforces_max_bytes_and_preserves_binary_body() {
        let mut raw = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\r\n".to_vec();
        raw.extend_from_slice(&[0x00, 0xff, 0x0d, 0x0a, 0x42, 0x43]);
        let mut cursor = std::io::Cursor::new(raw);
        let (body, ctype, hit_limit) = read_curl_response(&mut cursor, 4).unwrap();
        assert_eq!(body, [0x00, 0xff, 0x0d, 0x0a]);
        assert_eq!(ctype.as_deref(), Some("application/octet-stream"));
        assert!(hit_limit);
    }

    #[cfg(not(windows))]
    #[test]
    fn rejects_non_2xx_and_bare_redirects() {
        let not_found = b"HTTP/2 404\r\ncontent-type: text/html\r\n\r\nnope";
        assert!(read_curl_response(&mut std::io::Cursor::new(not_found), 64).is_none());

        let bare_redirect = b"HTTP/1.1 302 Found\r\n\r\n";
        assert!(read_curl_response(&mut std::io::Cursor::new(bare_redirect), 64).is_none());
    }
}
