//! Downloads for the training path (`--generate-tessdata`), with curl.

use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};

use super::TrainError;

/// Download `url` to `dest`. An HTTP error fails and writes no file, so an
/// error page is never taken for the file. A redirect must be https.
pub(super) fn fetch(url: &str, dest: &Path) -> Result<(), TrainError> {
    let output = Command::new("curl")
        .args(["-fsSL", "--proto-redir", "=https", "-o"])
        .arg(dest)
        .arg(url)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "curl failed for {url}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(())
}

/// [`fetch`], then keep the file only when its sha256 is `sha256`.
pub(super) fn fetch_pinned(url: &str, dest: &Path, sha256: &str) -> Result<(), TrainError> {
    fetch(url, dest)?;
    let got = format!("{:x}", Sha256::digest(std::fs::read(dest)?));
    if got != sha256 {
        std::fs::remove_file(dest)?;
        return Err(format!("{url} has sha256 {got}, expected {sha256}").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A local server that answers one request with `status` and `body`.
    fn serve_once(status: &'static str, body: &'static [u8]) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut buf) {
                    Ok(n) if n > 0 => head.extend_from_slice(&buf[..n]),
                    _ => return,
                }
            }
            let _ = write!(
                sock,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(body);
        });
        format!("http://{addr}/file")
    }

    #[test]
    fn an_error_page_is_not_saved_as_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("font.zip");
        let url = serve_once("403 Forbidden", b"<html>no</html>");
        fetch(&url, &dest).expect_err("403");
        assert!(!dest.exists());
    }

    #[test]
    fn a_pinned_download_is_kept_only_with_its_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("eng.traineddata");
        // sha256 of "hello"
        let pin = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

        let url = serve_once("200 OK", b"hullo");
        let err = fetch_pinned(&url, &dest, pin).expect_err("another file");
        assert!(err.to_string().contains(pin), "{err}");
        assert!(!dest.exists(), "the wrong file is not left behind");

        let url = serve_once("200 OK", b"hello");
        fetch_pinned(&url, &dest, pin).expect("the pinned file");
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello");
    }
}
