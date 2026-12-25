//! Blocking access to the device hub, for worker threads. The T3 server proxies it at
//! `/api/device-hub` and takes the session's sign-in on requests and sockets alike.

use std::io::{BufRead, BufReader};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use t3_cloud::Signer;
use ureq::{Agent, Body, http::Response};

use crate::protocol::Wire;

pub const RETRY_DELAY: Duration = Duration::from_secs(1);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug)]
pub struct Hub {
    /// The server's address with the hub's path, without a trailing slash.
    pub base: String,
    pub signer: Signer,
    pub host: String,
    pub device: String,
    pub wire: Wire,
}

impl Hub {
    /// `{device}` in the path becomes the device's id.
    pub fn url(&self, path: &str) -> String {
        let vendor = match self.wire {
            Wire::Sim => "/vendor/serve-sim",
            Wire::Emu => "/vendor/serve-emu",
        };
        let path = path.replace("{device}", &encode(&self.device));
        let mark = if path.contains('?') { '&' } else { '?' };
        format!("{}{vendor}{path}{mark}hostId={}", self.base, encode(&self.host))
    }

    pub fn socket_url(&self, path: &str) -> String {
        self.url(path).replacen("http", "ws", 1)
    }

    pub fn get(&self, agent: &Agent, path: &str) -> Result<Response<Body>, ureq::Error> {
        self.signer.sign(agent.get(self.url(path))).call()
    }

    pub fn get_json(&self, agent: &Agent, path: &str) -> Option<Value> {
        let mut answer = self.get(agent, path).ok()?;
        answer.status().is_success().then(|| answer.body_mut().read_json().ok())?
    }

    pub fn post(
        &self,
        agent: &Agent,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Response<Body>, ureq::Error> {
        let request = self.signer.sign(agent.post(self.url(path)));
        match body {
            Some(body) => request.send_json(body),
            None => request.send_empty(),
        }
    }
}

fn encode(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        out
    })
}

/// An agent that hands back error statuses and gives up when the server is silent this long.
pub fn agent(silence: Duration) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_per_read(Some(silence))
        .build()
        .into()
}

/// Lets the UI end a worker that may be asleep or blocked on the network.
#[derive(Default)]
pub struct Halt {
    state: Mutex<HaltState>,
    woken: Condvar,
}

#[derive(Default)]
struct HaltState {
    stopped: bool,
    agent: Option<Agent>,
}

impl Halt {
    pub fn stopped(&self) -> bool {
        lock(&self.state).stopped
    }

    /// Makes `agent` the one [`Halt::cut`] and [`Halt::stop`] interrupt. False once stopped.
    pub fn guard(&self, agent: &Agent) -> bool {
        let mut state = lock(&self.state);
        state.agent = Some(agent.clone());
        !state.stopped
    }

    /// Ends the request in flight, so the worker starts another.
    pub fn cut(&self) {
        if let Some(agent) = lock(&self.state).agent.take() {
            agent.shutdown();
        }
    }

    /// Returns whether this call was the one that stopped it.
    pub fn stop(&self) -> bool {
        let first = !std::mem::replace(&mut lock(&self.state).stopped, true);
        self.cut();
        self.woken.notify_all();
        first
    }

    /// Sleeps, and returns whether to carry on.
    pub fn pause(&self, time: Duration) -> bool {
        let state = lock(&self.state);
        let (state, _) = self
            .woken
            .wait_timeout_while(state, time, |state| !state.stopped)
            .unwrap_or_else(PoisonError::into_inner);
        !state.stopped
    }
}

/// Work on its own thread that ends when this is dropped.
#[must_use = "dropping it ends the work"]
pub struct Worker(Arc<Halt>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Worker {
    fn spawn(work: impl FnOnce(&Halt) + Send + 'static) -> Self {
        let halt = Arc::new(Halt::default());
        let theirs = Arc::clone(&halt);
        std::thread::spawn(move || work(&theirs));
        Self(halt)
    }

    /// Follows a server-sent event stream, reconnecting until dropped.
    pub fn events(hub: Hub, path: String, on: impl Fn(Value) + Send + 'static) -> Self {
        Self::spawn(move |halt| {
            loop {
                let agent = agent(Duration::from_secs(120));
                if !halt.guard(&agent) {
                    return;
                }
                if let Ok(answer) = hub.get(&agent, &path)
                    && answer.status().is_success()
                {
                    let lines = BufReader::new(answer.into_body().into_reader()).lines();
                    for line in lines.map_while(Result::ok) {
                        if let Some(data) = line.strip_prefix("data:")
                            && let Ok(event) = serde_json::from_str(data.trim())
                        {
                            on(event);
                        }
                    }
                }
                if !halt.pause(RETRY_DELAY) {
                    return;
                }
            }
        })
    }

    /// Reads a JSON route again and again. A failed read is skipped.
    pub fn poll(
        hub: Hub,
        path: String,
        every: Duration,
        on: impl Fn(Value) + Send + 'static,
    ) -> Self {
        Self::spawn(move |halt| {
            loop {
                let agent = agent(Duration::from_secs(10));
                if !halt.guard(&agent) {
                    return;
                }
                if let Some(answer) = hub.get_json(&agent, &path) {
                    on(answer);
                }
                if !halt.pause(every) {
                    return;
                }
            }
        })
    }
}
