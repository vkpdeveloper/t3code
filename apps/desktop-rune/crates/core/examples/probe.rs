//! Prints what a server method answers: `probe <http-base> <credential> <method> [payload-json]`.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use t3_core::{StreamEvent, session::Session};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [base, credential, method, rest @ ..] = args.as_slice() else {
        return Err("usage: probe <http-base> <credential> <method> [payload-json]".into());
    };
    let payload =
        rest.first().map_or(Ok(serde_json::json!({})), |raw| serde_json::from_str(raw))?;
    let client = Session::sign_in(base, credential)?.connect(|why| eprintln!("closed: {why}"))?;
    let (tx, rx) = channel();
    // Following it as a stream prints both kinds of method: a plain call only ends.
    let _subscription = client.subscribe(method, payload, move |event| drop(tx.send(event)));
    loop {
        match rx.recv_timeout(Duration::from_secs(4)) {
            Ok(StreamEvent::Values(values)) => values.iter().for_each(|v| println!("{v}")),
            Ok(StreamEvent::End(end)) => return end.map_err(Into::into),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}
