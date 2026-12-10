//! `t3-machine-agent`: reports this machine's health to T3 Code.
//!
//! `run` is the daemon. `attach` pipes the daemon's NDJSON to stdout and commands from stdin,
//! starting the daemon first if needed, so T3 only ever needs `ssh <host> ... attach`.

mod actions;
mod daemon;
mod paths;
mod protocol;
mod sampler;
mod service;
mod slow;

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: t3-machine-agent <run|attach|install|uninstall|status|version>";

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_default();
    let result = match command.as_str() {
        "run" => daemon::run(),
        "attach" => attach(),
        "install" => print_json(&service::install()),
        "uninstall" => {
            service::uninstall();
            Ok(())
        }
        "status" => print_json(&service::status()),
        "version" => {
            println!("{}", protocol::AGENT_VERSION);
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("t3-machine-agent {command}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_json(value: &impl serde::Serialize) -> io::Result<()> {
    let line = serde_json::to_string(value).map_err(io::Error::other)?;
    writeln!(io::stdout(), "{line}")
}

fn connect_or_start() -> io::Result<UnixStream> {
    let socket = paths::socket_path();
    if let Ok(stream) = UnixStream::connect(&socket) {
        return Ok(stream);
    }
    // No daemon: let the service manager start it, else start one that outlives this SSH
    // session, in its own process group and with no stdio tied to the session.
    if !service::start_installed() {
        Command::new(std::env::current_exe()?)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => return Ok(stream),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn attach() -> io::Result<()> {
    let stream = connect_or_start()?;
    let from_daemon = stream.try_clone()?;
    thread::spawn(move || {
        let _ = pump(from_daemon, io::stdout().lock());
        // The daemon went away; T3 reconnects, which starts it again.
        std::process::exit(0);
    });
    let _ = pump(io::stdin().lock(), &stream);
    Ok(())
}

/// Forwards bytes as they arrive. `io::copy` splices fd to fd on Linux, which held replies
/// back for seconds until more output followed.
fn pump(mut from: impl Read, mut to: impl Write) -> io::Result<()> {
    let mut buffer = [0; 16 * 1024];
    loop {
        let read = from.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&buffer[..read])?;
        to.flush()?;
    }
}
