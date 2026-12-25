//! Made-up pictures for scenes, over HTTP on this computer. A scene includes this file with
//! `#[path]`. Every name gets its own; a name with `nobody` in it is not found.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::OnceLock;
use std::time::Duration;

/// Where the pictures are, without a slash at the end.
pub fn base() -> &'static str {
    static BASE: OnceLock<String> = OnceLock::new();
    BASE.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("its address"));
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0; 2048];
                let read = stream.read(&mut request).unwrap_or_default();
                let request = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or_default();
                std::thread::sleep(Duration::from_millis(80));
                let (status, body) = match path.contains("nobody") {
                    true => ("404 Not Found", String::new()),
                    false => ("200 OK", draw(path)),
                };
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: image/svg+xml\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        });
        base
    })
}

/// A person's picture.
#[allow(dead_code)]
pub fn person(login: &str) -> String {
    format!("{}/{login}.svg", base())
}

/// What a server answers to `assets.createUrl` for a project's icon.
#[allow(dead_code)]
pub fn icon(folder: &str) -> serde_json::Value {
    let name = folder.rsplit('/').next().unwrap_or_default();
    serde_json::json!({ "relativeUrl": format!("/icon/v1-{name}.svg"), "expiresAt": 0 })
}

fn draw(path: &str) -> String {
    let hue = path.bytes().fold(7_u32, |sum, byte| (sum * 31 + u32::from(byte)) % 360);
    let (back, front) =
        (format!("hsl({hue},60%,38%)"), format!("hsl({},75%,74%)", (hue + 40) % 360));
    let shape = if path.starts_with("/icon") {
        format!("<path d='M50 14 86 82H14Z' fill='{front}'/>")
    } else {
        format!(
            "<circle cx='50' cy='40' r='19' fill='{front}'/><circle cx='50' cy='100' r='36' fill='{front}'/>"
        )
    };
    let corner = if path.starts_with("/icon") { 24 } else { 0 };
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'><rect width='100' height='100' rx='{corner}' fill='{back}'/>{shape}</svg>"
    )
}
