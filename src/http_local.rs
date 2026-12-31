//! Zero-dependency, proxy-free localhost HTTP/1.1 client for talking to
//! local AI servers (ComfyUI, Ollama, A1111/Forge, LM Studio) in <1ms.
//! Properly honors Content-Length & chunked end markers so HTTP keep-alive servers never stall.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub struct LocalHttpResponse {
    pub status: u16,
    pub body: String,
}

fn parse_host_port_path(url: &str) -> Result<(String, u16, String), String> {
    let trimmed = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("Unsupported URL scheme: {url}"))?;

    let (host_port, path) = match trimmed.find('/') {
        Some(idx) => (&trimmed[..idx], &trimmed[idx..]),
        None => (trimmed, "/"),
    };

    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => {
            let port: u16 = p
                .parse()
                .map_err(|_| format!("Invalid port in URL: {url}"))?;
            (h.to_string(), port)
        }
        None => (host_port.to_string(), 80),
    };

    Ok((host, port, path.to_string()))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn decode_chunked(raw: &[u8]) -> String {
    let mut out = Vec::new();
    let mut rest = raw;
    loop {
        let Some(pos) = rest.windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_line = String::from_utf8_lossy(&rest[..pos]);
        let len_hex = len_line.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(len_hex, 16) else {
            break;
        };
        rest = &rest[pos + 2..];
        if len == 0 {
            break;
        }
        if rest.len() < len {
            out.extend_from_slice(rest);
            break;
        }
        out.extend_from_slice(&rest[..len]);
        rest = &rest[len..];
        if rest.starts_with(b"\r\n") {
            rest = &rest[2..];
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn chunked_is_complete(body: &[u8]) -> bool {
    body == b"0\r\n\r\n" || body.windows(5).any(|w| w == b"\r\n0\r\n")
}

fn parse_headers(headers_bytes: &[u8]) -> (u16, Option<usize>, bool) {
    let text = String::from_utf8_lossy(headers_bytes);
    let mut status = 0u16;
    let mut content_length = None;
    let mut is_chunked = false;

    for (idx, line) in text.lines().enumerate() {
        if idx == 0 {
            status = line
                .split_whitespace()
                .nth(1)
                .and_then(|c| c.parse::<u16>().ok())
                .unwrap_or(0);
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vl = v.trim().to_ascii_lowercase();
            if kl == "content-length" {
                content_length = vl.parse::<usize>().ok();
            } else if kl == "transfer-encoding" && vl.contains("chunked") {
                is_chunked = true;
            }
        }
    }
    (status, content_length, is_chunked)
}

fn send_request(
    method: &str,
    url: &str,
    json_body: Option<&str>,
    timeout_ms: u64,
) -> Result<LocalHttpResponse, String> {
    let (host, port, path) = parse_host_port_path(url)?;
    let ip = if host == "localhost" {
        "127.0.0.1"
    } else {
        &host
    };
    let addr: SocketAddr = format!("{ip}:{port}")
        .parse()
        .map_err(|e| format!("Invalid address {ip}:{port}: {e}"))?;

    let timeout = Duration::from_millis(timeout_ms);
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| format!("Connect failed ({ip}:{port}): {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let body = json_body.unwrap_or("");
    let req = if json_body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    } else {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"
        )
    };

    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Write failed: {e}"))?;

    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut parsed_meta: Option<(u16, Option<usize>, bool)> = None;

    loop {
        if Instant::now() >= deadline {
            if parsed_meta.is_some() {
                break;
            }
            return Err(format!("Read timeout ({url})"));
        }

        // Update remaining socket timeout cleanly
        let rem = deadline.saturating_duration_since(Instant::now());
        let _ = stream.set_read_timeout(Some(rem.max(Duration::from_millis(20))));

        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);

                // Skip any intermediate HTTP 100 Continue response
                while header_end.is_none() {
                    if let Some(end) = find_header_end(&raw) {
                        let (st, cl, ch) = parse_headers(&raw[..end]);
                        if st == 100 {
                            raw.drain(..end);
                            continue;
                        }
                        header_end = Some(end);
                        parsed_meta = Some((st, cl, ch));
                    } else {
                        break;
                    }
                }

                // Exit immediately as soon as full response body is received (even if server keeps socket open!)
                if let (Some(end), Some((status, content_length, is_chunked))) = (header_end, parsed_meta) {
                    let body_slice = &raw[end..];
                    if status == 204 || status == 304 {
                        break;
                    }
                    if let Some(cl) = content_length {
                        if body_slice.len() >= cl {
                            break;
                        }
                    } else if is_chunked && chunked_is_complete(body_slice) {
                        break;
                    }
                }

                if raw.len() > 4 * 1024 * 1024 {
                    break;
                }
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                if parsed_meta.is_some() {
                    break;
                }
                return Err(format!("Read timeout ({url})"));
            }
            Err(e) => {
                if parsed_meta.is_some() {
                    break;
                }
                return Err(format!("Read failed: {e}"));
            }
        }
    }

    let Some(end) = header_end else {
        return Err("Malformed HTTP response".to_string());
    };
    let (status, content_length, is_chunked) = parsed_meta.unwrap_or((0, None, false));
    let body_bytes = &raw[end..];

    let final_body = if is_chunked {
        decode_chunked(body_bytes)
    } else if let Some(cl) = content_length {
        let take = cl.min(body_bytes.len());
        String::from_utf8_lossy(&body_bytes[..take]).into_owned()
    } else {
        String::from_utf8_lossy(body_bytes).into_owned()
    };

    Ok(LocalHttpResponse {
        status,
        body: final_body,
    })
}

pub fn get_json(url: &str, timeout_ms: u64) -> Result<LocalHttpResponse, String> {
    send_request("GET", url, None, timeout_ms)
}

pub fn post_json(url: &str, body: &str, timeout_ms: u64) -> Result<LocalHttpResponse, String> {
    send_request("POST", url, Some(body), timeout_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn test_parse_url() {
        let (h, p, path) = parse_host_port_path("http://127.0.0.1:8188/free").unwrap();
        assert_eq!(h, "127.0.0.1");
        assert_eq!(p, 8188);
        assert_eq!(path, "/free");
    }

    #[test]
    fn test_decode_chunked() {
        let raw = b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        assert_eq!(decode_chunked(raw), "hello world");
    }

    #[test]
    fn test_keepalive_content_length_does_not_stall() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req);
            // Send Content-Length response and deliberately hold socket open for 2 seconds!
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: keep-alive\r\n\r\n{\"ok\":true}";
            let _ = sock.write_all(resp.as_bytes());
            let _ = sock.flush();
            thread::sleep(Duration::from_secs(2));
        });

        let t0 = Instant::now();
        let res = get_json(&format!("http://127.0.0.1:{port}/test"), 1500).unwrap();
        let elapsed = t0.elapsed();
        assert_eq!(res.status, 200);
        assert_eq!(res.body, "{\"ok\":true}");
        assert!(elapsed < Duration::from_millis(400), "Keep-alive stalled for {:?}", elapsed);
        drop(handle);
    }

    #[test]
    fn test_chunked_and_100_continue() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = sock.read(&mut req);
            let resp = "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nA\r\n{\"models\":\r\n2\r\n[]\r\n1\r\n}\r\n0\r\n\r\n";
            let _ = sock.write_all(resp.as_bytes());
            let _ = sock.flush();
        });

        let res = post_json(&format!("http://127.0.0.1:{port}/api"), "{}", 1500).unwrap();
        assert_eq!(res.status, 200);
        assert_eq!(res.body, "{\"models\":[]}");
    }
}
