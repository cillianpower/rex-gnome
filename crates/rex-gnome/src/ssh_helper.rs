//! Opens the tunnel to an `ssh://` host with the helper that Rex has for
//! its apps, `rex __internal ssh-tunnel`.
//!
//! Rex for Mac reaches its hosts with the same helper, so a host behaves
//! the same in both apps. The helper starts the server on the other machine
//! if none runs there, forwards its socket, and keeps the connection open.
//! It also takes the questions of `ssh`, such as a passphrase or a new host
//! key, and hands them to the app.
//!
//! The helper writes one JSON object to a line, and reads the same:
//!
//! - `prompt`, with an `id` and a `text`: `ssh` asks something. The app
//!   writes `answer` with the `id` and the answer as its `text`, or `cancel`
//!   with the `id`.
//! - `done`, with an `id`: the question is over, answered or not.
//! - `ready`, with the `socket` on this machine that reaches the server.
//! - `exit`, with a `reason`: the helper ends.
//!
//! The helper ends when its input closes. It has no promise to stay as it
//! is, so the app falls back to its own `ssh` when the helper does not
//! speak this way.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

/// Why the helper gave no tunnel.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// This `rex` has no helper that the app can talk to.
    Unusable(String),
    /// The helper could not reach the host, and says why.
    Failed(String),
}

/// A tunnel that the helper keeps open.
pub struct Helper {
    /// The socket on this machine that reaches the server. The helper
    /// makes it, and removes it.
    pub socket: PathBuf,
    pub child: Child,
    /// Reads what the helper says, and holds its input open.
    talk: JoinHandle<()>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        // The helper ends, and its ssh with it, when its input closes.
        self.talk.abort();
    }
}

/// One line from the helper.
#[derive(Debug, PartialEq)]
enum Message {
    Ready {
        socket: PathBuf,
    },
    Prompt {
        id: String,
        text: String,
    },
    Done {
        id: String,
    },
    Exit {
        reason: String,
    },
    /// A message the app has no use for.
    Other,
}

/// Reads a line of the helper. A line that is not one of its messages is
/// nothing.
fn parse(line: &str) -> Option<Message> {
    let message: Value = serde_json::from_str(line).ok()?;
    let text = |name: &str| message.get(name).and_then(Value::as_str).map(str::to_owned);
    Some(match message.get("type")?.as_str()? {
        "ready" => match (text("network").as_deref(), text("socket")) {
            (Some("unix"), Some(socket)) if !socket.is_empty() => Message::Ready {
                socket: PathBuf::from(socket),
            },
            // A way to the server that this app does not know.
            _ => Message::Exit {
                reason: "the tunnel is of a kind this app can’t use".to_owned(),
            },
        },
        "prompt" => Message::Prompt {
            id: text("id")?,
            text: text("text").unwrap_or_default(),
        },
        "done" => Message::Done { id: text("id")? },
        "exit" => Message::Exit {
            // What comes after the first line is what ssh printed.
            reason: text("reason")
                .and_then(|reason| reason.lines().next().map(str::to_owned))
                .unwrap_or_else(|| "the tunnel ended".to_owned()),
        },
        _ => Message::Other,
    })
}

/// The line that answers a question, or cancels it.
fn reply(id: &str, answer: Option<&str>) -> String {
    let message = match answer {
        Some(answer) => json!({"type": "answer", "id": id, "text": answer}),
        None => json!({"type": "cancel", "id": id}),
    };
    format!("{message}\n")
}

/// Asks the person a question of `ssh`, in the dialog that the app shows as
/// its askpass program. `None` is a cancel.
async fn ask(text: &str) -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let output = Command::new(program)
        .env(crate::askpass::ASKPASS_ENV, "1")
        .arg(text)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    output.status.success().then(|| {
        String::from_utf8_lossy(&output.stdout)
            .trim_end_matches('\n')
            .to_owned()
    })
}

/// Follows the helper until it ends: says when the tunnel is ready, and
/// answers its questions.
async fn talk(output: ChildStdout, mut input: ChildStdin, ready: oneshot::Sender<Result<PathBuf, Failure>>) {
    let mut lines = BufReader::new(output).lines();
    let mut ready = Some(ready);
    // Whether the helper has said anything that the app knows.
    let mut understood = false;
    let (answers, mut answered) = mpsc::unbounded_channel::<(String, Option<String>)>();
    let mut asking: HashMap<String, JoinHandle<()>> = HashMap::new();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else {
                    break;
                };
                let Some(message) = parse(&line) else {
                    continue;
                };
                understood = true;
                match message {
                    Message::Ready { socket } => {
                        if let Some(ready) = ready.take() {
                            let _ = ready.send(Ok(socket));
                        }
                    }
                    Message::Prompt { id, text } => {
                        tracing::debug!(%id, "ssh asks a question through the tunnel helper");
                        let answers = answers.clone();
                        let key = id.clone();
                        let question = tokio::spawn(async move {
                            let answer = ask(&text).await;
                            let _ = answers.send((id, answer));
                        });
                        asking.insert(key, question);
                    }
                    // The helper can end a question itself, and the dialog goes.
                    Message::Done { id } => {
                        tracing::debug!(%id, "the tunnel helper ended a question");
                        if let Some(question) = asking.remove(&id) {
                            question.abort();
                        }
                    }
                    Message::Exit { reason } => {
                        if let Some(ready) = ready.take() {
                            let _ = ready.send(Err(Failure::Failed(reason)));
                        }
                        break;
                    }
                    Message::Other => {}
                }
            }
            Some((id, answer)) = answered.recv() => {
                if asking.remove(&id).is_none() {
                    continue;
                }
                tracing::debug!(%id, answered = answer.is_some(), "the person answered a question of ssh");
                if input.write_all(reply(&id, answer.as_deref()).as_bytes()).await.is_err() {
                    break;
                }
                let _ = input.flush().await;
            }
        }
    }
    for question in asking.into_values() {
        question.abort();
    }
    if let Some(ready) = ready.take() {
        let _ = ready.send(Err(if understood {
            Failure::Failed("the tunnel ended before it was ready".to_owned())
        } else {
            Failure::Unusable("rex said nothing that the app knows".to_owned())
        }));
    }
}

/// Opens a tunnel to the Rex server at an `ssh://` address. `agent` is the
/// socket of the agent that `ssh` asks for keys, if the settings name one.
pub async fn open(rex: &Path, address: &str, agent: Option<String>) -> Result<Helper, Failure> {
    let mut command = Command::new(rex);
    command
        .arg("__internal")
        .arg("ssh-tunnel")
        .arg(address)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(agent) = agent {
        command.env("SSH_AUTH_SOCK", agent);
    }
    let mut child = command
        .spawn()
        .map_err(|error| Failure::Unusable(format!("could not run rex: {error}")))?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Failure::Unusable("rex has no input or output".to_owned()));
    };
    let (ready, is_ready) = oneshot::channel();
    let talk = tokio::spawn(talk(output, input, ready));
    match is_ready.await {
        Ok(Ok(socket)) => Ok(Helper { socket, child, talk }),
        Ok(Err(failure)) => Err(failure),
        Err(_) => Err(Failure::Failed("the tunnel ended before it was ready".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_messages_of_the_helper() {
        assert_eq!(
            parse(
                r#"{"type":"ready","version":1,"network":"unix","socket":"/run/user/1000/rex/ssh/a.sock","mode":"forward","remote_socket":"/run/user/1000/rex/server.sock"}"#
            ),
            Some(Message::Ready {
                socket: PathBuf::from("/run/user/1000/rex/ssh/a.sock")
            })
        );
        assert_eq!(
            parse(r#"{"type":"prompt","id":"1","kind":"confirm","text":"Are you sure (yes/no)? ","pid":7}"#),
            Some(Message::Prompt {
                id: "1".to_owned(),
                text: "Are you sure (yes/no)? ".to_owned()
            })
        );
        assert_eq!(
            parse(r#"{"type":"done","id":"1","reason":"answered"}"#),
            Some(Message::Done { id: "1".to_owned() })
        );
        assert_eq!(
            parse(
                r#"{"type":"exit","reason":"ssh could not connect to the host\nssh printed:\n  more","error_kind":"connect"}"#
            ),
            Some(Message::Exit {
                reason: "ssh could not connect to the host".to_owned()
            })
        );
        assert_eq!(parse(r#"{"type":"something-new"}"#), Some(Message::Other));
        // A tunnel that is not a socket on this machine is no use here.
        assert!(matches!(
            parse(r#"{"type":"ready","network":"tcp","socket":"127.0.0.1:1"}"#),
            Some(Message::Exit { .. })
        ));
    }

    #[test]
    fn ignores_what_is_not_a_message() {
        assert_eq!(
            parse("Error: unknown command \"ssh-tunnel\" for \"rex __internal\""),
            None
        );
        assert_eq!(parse(r#"{"no":"type"}"#), None);
        assert_eq!(parse(r#"{"type":"prompt"}"#), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn answers_and_cancels_a_question() {
        assert_eq!(
            reply("1", Some("it's \"quoted\"")),
            "{\"id\":\"1\",\"text\":\"it's \\\"quoted\\\"\",\"type\":\"answer\"}\n"
        );
        assert_eq!(reply("2", None), "{\"id\":\"2\",\"type\":\"cancel\"}\n");
    }
}
