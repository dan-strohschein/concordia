//! JSON-RPC lines to a client over its stdin and stdout.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

/// Why a call got no result.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    /// The client's end is closed.
    Closed,
    /// No answer in time.
    Silent,
    /// The client's engine refused the call: its JSON-RPC error object.
    Refused(Value),
}

type Answer = Result<Value, Value>;

/// One client's pipe; clones share it.
#[derive(Clone)]
pub struct Pipe {
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    /// `None` once closed.
    writer: Option<Box<dyn Write + Send>>,
    waiting: BTreeMap<u64, Sender<Answer>>,
    next: u64,
}

impl Pipe {
    /// A pipe that writes to `writer` and reads answers from `reader` on its own thread.
    pub fn new(
        writer: impl Write + Send + 'static,
        reader: impl Read + Send + 'static,
    ) -> std::io::Result<Self> {
        let pipe = Self {
            shared: Arc::new(Mutex::new(Shared {
                writer: Some(Box::new(writer)),
                waiting: BTreeMap::new(),
                next: 1,
            })),
        };
        let reading = pipe.clone();
        std::thread::Builder::new()
            .name("playtest-client".into())
            .spawn(move || reading.read(reader))?;
        Ok(pipe)
    }

    /// Closes this end, which ends the client; waiting calls fail.
    pub fn close(&self) {
        let mut shared = self.lock();
        shared.writer = None;
        shared.waiting.clear();
    }

    /// True once either end closed.
    pub fn is_closed(&self) -> bool {
        self.lock().writer.is_none()
    }

    /// Calls `method` as `actor` and waits up to `limit` for the answer.
    pub fn call(
        &self,
        actor: &str,
        method: &str,
        params: &Value,
        limit: Duration,
    ) -> Result<Value, CallError> {
        let answer = self.send(actor, method, params)?;
        match answer.recv_timeout(limit) {
            Ok(answer) => answer.map_err(CallError::Refused),
            Err(RecvTimeoutError::Timeout) => Err(CallError::Silent),
            Err(RecvTimeoutError::Disconnected) => Err(CallError::Closed),
        }
    }

    /// Writes the call, after one that makes `actor` the session's, as one piece: calls from
    /// several threads never act as each other.
    fn send(
        &self,
        actor: &str,
        method: &str,
        params: &Value,
    ) -> Result<Receiver<Answer>, CallError> {
        let mut shared = self.lock();
        let id = shared.next;
        shared.next += 1;
        let open = json!({"client": "play-test", "actor": actor});
        let lines = format!(
            "{}\n{}\n",
            json!({"jsonrpc": "2.0", "id": 0, "method": "session.open", "params": open}),
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        );
        let writer = shared.writer.as_mut().ok_or(CallError::Closed)?;
        let written = writer
            .write_all(lines.as_bytes())
            .and_then(|()| writer.flush());
        if written.is_err() {
            shared.writer = None;
            return Err(CallError::Closed);
        }
        let (answer, answered) = channel();
        shared.waiting.insert(id, answer);
        Ok(answered)
    }

    fn read(&self, reader: impl Read) {
        for line in BufReader::new(reader).lines().map_while(Result::ok) {
            self.take(&line);
        }
        self.close();
    }

    /// Gives an answer to the call waiting for it.
    fn take(&self, line: &str) {
        let Ok(Value::Object(mut reply)) = serde_json::from_str::<Value>(line) else {
            return tracing::warn!(target: "concordia::playtest", line, "a client wrote something that isn't JSON-RPC");
        };
        let id = reply.get("id").and_then(Value::as_u64);
        let Some(waiting) = id.and_then(|id| self.lock().waiting.remove(&id)) else {
            return;
        };
        let answer = match reply.remove("error") {
            Some(error) => Err(error),
            None => Ok(reply.remove("result").unwrap_or_default()),
        };
        // The caller may have stopped waiting.
        let _ = waiting.send(answer);
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for Pipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipe")
            .field("closed", &self.is_closed())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::pipe;

    const LONG: Duration = Duration::from_secs(10);

    /// A client that answers with `answer`, a line per request line; it ends when that is `None`.
    fn client(answer: impl Fn(Value) -> Option<String> + Send + 'static) -> Pipe {
        let (requests, ours) = pipe().unwrap();
        let (theirs, mut answers) = pipe().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(requests).lines().map_while(Result::ok) {
                let request = serde_json::from_str(&line).unwrap();
                let Some(line) = answer(request) else { return };
                answers.write_all(line.as_bytes()).unwrap();
            }
        });
        Pipe::new(ours, theirs).unwrap()
    }

    fn reply(request: &Value, key: &str, value: &Value) -> String {
        format!("{}\n", json!({"id": request["id"], key: value}))
    }

    #[test]
    fn answers_reach_their_callers_from_many_threads() {
        let pipe = client(|r| Some(reply(&r, "result", &r["params"])));
        std::thread::scope(|s| {
            for thread in 0..4 {
                let pipe = pipe.clone();
                s.spawn(move || {
                    for i in 0..50 {
                        let params = json!({"thread": thread, "i": i});
                        let answer = pipe.call("agent:a", "echo", &params, LONG);
                        assert_eq!(answer, Ok(params));
                    }
                });
            }
        });
    }

    #[test]
    fn a_call_acts_as_its_actor_and_a_refusal_comes_back() {
        let actor = Mutex::new(Value::Null);
        let pipe = client(move |r| {
            if r["method"] == "session.open" {
                *actor.lock().unwrap() = r["params"]["actor"].clone();
                return Some("not json\n".into());
            }
            Some(reply(&r, "error", &actor.lock().unwrap()))
        });
        for actor in ["agent:a", "human:local"] {
            let answer = pipe.call(actor, "x", &json!({}), LONG);
            assert_eq!(answer, Err(CallError::Refused(json!(actor))));
        }
    }

    #[test]
    fn a_silent_client_and_a_gone_one_are_told_apart() {
        let quiet = client(|_| Some("\n".into()));
        let short = Duration::from_millis(20);
        assert_eq!(
            quiet.call("agent:a", "x", &json!({}), short),
            Err(CallError::Silent)
        );
        let gone = client(|_| None);
        assert_eq!(
            gone.call("agent:a", "x", &json!({}), LONG),
            Err(CallError::Closed)
        );
        let closed = client(|_| Some("\n".into()));
        closed.close();
        assert!(closed.is_closed());
        assert_eq!(
            closed.call("agent:a", "x", &json!({}), LONG),
            Err(CallError::Closed)
        );
    }
}
