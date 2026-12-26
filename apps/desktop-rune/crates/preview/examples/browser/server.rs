//! A made-up shop on this computer. It remembers what was asked of it and what its pages say.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

/// Each request's path, and its cookies.
static ASKED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn asked(path: &str) -> Vec<String> {
    let asked = ASKED.lock().expect("the requests");
    asked.iter().filter(|(known, _)| known == path).map(|(_, cookies)| cookies.clone()).collect()
}

/// The last thing a page said that starts with `about`.
pub fn said(about: &str) -> Option<String> {
    let said = SAID.lock().expect("the words");
    said.iter().rev().find_map(|word| word.strip_prefix(about)).map(|word| word.trim().to_owned())
}

pub fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = format!("http://{}", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || answer(stream));
        }
    });
    address
}

/// An address nothing listens on.
pub fn nowhere() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    format!("http://{}/", listener.local_addr().expect("its address"))
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut request = Vec::new();
    let mut part = [0; 4096];
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let read = stream.read(&mut part)?;
        if read == 0 {
            return Ok(());
        }
        request.extend_from_slice(&part[..read]);
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
    let cookies = request.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("cookie").then(|| value.trim().to_owned())
    });
    if let Some(word) = path.strip_prefix("/said?") {
        SAID.lock().expect("the words").push(word.replace("%20", " "));
    } else {
        ASKED.lock().expect("the requests").push((path.clone(), cookies.unwrap_or_default()));
    }
    let (kind, extra, body) = match path.split('?').next().unwrap_or_default() {
        "/" => ("text/html; charset=utf-8", "", include_str!("shop.html")),
        "/basket" => ("text/html; charset=utf-8", "", include_str!("basket.html")),
        "/prices.csv" => (
            "text/csv",
            "Content-Disposition: attachment; filename=\"prices.csv\"\r\n",
            "item,price\nKettle,12\nTeapot,15\n",
        ),
        _ => ("text/plain", "", ""),
    };
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{extra}\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}
