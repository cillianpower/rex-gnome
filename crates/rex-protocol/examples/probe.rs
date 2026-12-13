//! Exercises the protocol against a running Rex server.
//!
//! Creates a throwaway session, types a command into its terminal, reads the
//! terminal's data stream, and destroys the session again.
//!
//! ```sh
//! cargo run -p rex-protocol --example probe            # the local server
//! cargo run -p rex-protocol --example probe -- https://host.example.ts.net
//! ```
//!
//! Pass `--dump FILE` to save the raw snapshot for decoder tests, and
//! `--command JSON` to run a program instead of the login shell, as a JSON
//! array of the program and its arguments.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use rex_protocol::stream::{TerminalDemux, TerminalItem};
use rex_protocol::types::{Attached, Created, DataTicket, SessionList};
use rex_protocol::{
    ClientInfo, ControlClient, ControlEvent, DataEvent, DataStream, Endpoint, TERMINAL_SHELL_FLAVOR,
    TERMINAL_SUBPROTOCOL,
};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<()> {
    let mut endpoint = None;
    let mut dump = None;
    let mut command: Option<serde_json::Value> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dump" => dump = Some(args.next().context("--dump needs a file")?),
            "--command" => {
                let json = args.next().context("--command needs a JSON array")?;
                command = Some(serde_json::from_str(&json).context("--command is not JSON")?);
            }
            other => endpoint = Some(Endpoint::parse(other)?),
        }
    }
    let endpoint = endpoint.or_else(Endpoint::local).context("no server endpoint")?;
    println!("server: {endpoint}");

    let info = ClientInfo {
        kind: "other".into(),
        platform: "linux".into(),
        name: "rex-protocol-probe".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        label: None,
    };
    let mut connection = ControlClient::connect(&endpoint, &info, None).await?;
    let client = connection.client.clone();
    println!(
        "welcome: api revision {} (server speaks up to {}), client {}",
        connection.welcome.api_revision,
        connection.welcome.api_server_revision,
        connection
            .welcome
            .client
            .as_ref()
            .map_or("-", |client| client.id.as_str()),
    );

    tokio::spawn(async move {
        while let Some(event) = connection.events.recv().await {
            match event {
                ControlEvent::Event { seq, event } => {
                    let text = format!("{event:?}");
                    println!("event {seq}: {}", text.chars().take(160).collect::<String>());
                }
                ControlEvent::Closed { code, reason } => println!("control closed: {code:?} {reason}"),
            }
        }
    });

    let sessions: SessionList = client.call("session.list", json!({})).await?;
    println!(
        "sessions: {:?}",
        sessions.sessions.iter().map(|s| &s.label).collect::<Vec<_>>()
    );

    let mut block = json!({"flavor": TERMINAL_SHELL_FLAVOR});
    if let Some(command) = command {
        // Run the program directly, not through the login shell.
        block["options"] = json!({"shell": "none", "command": command});
    }
    let created: Created = client
        .call(
            "session.create",
            json!({
                "label": "rex-gnome-probe",
                "initial_windows": [{"layout": {"block": block}}],
            }),
        )
        .await?;
    let session_id = created.session_id.context("no session id")?;
    let block_id = created
        .initial_windows
        .first()
        .and_then(|window| window.block_ids.first())
        .context("no block id")?
        .clone();

    let result = run(&client, &endpoint, &session_id, &block_id, dump.as_deref()).await;
    let _: serde_json::Value = client
        .call("session.destroy", json!({"session_id": session_id}))
        .await?;
    println!("destroyed the probe session");
    result
}

async fn run(
    client: &ControlClient,
    endpoint: &Endpoint,
    session_id: &str,
    block_id: &str,
    dump: Option<&str>,
) -> Result<()> {
    let attached: Attached = client.call("session.attach", json!({"session_id": session_id})).await?;
    println!(
        "attached: revision {}, {} window(s)",
        attached.view.revision,
        attached.view.windows.len()
    );

    let _: serde_json::Value = client
        .call_block(
            "com.superlogical.terminal.write",
            session_id,
            block_id,
            json!({"data": "printf '\\033[1;31mred\\033[0m plain\\n'\n"}),
        )
        .await?;
    tokio::time::sleep(Duration::from_millis(700)).await;

    let ticket: DataTicket = client
        .call(
            "data.connect",
            json!({
                "session_id": session_id,
                "block_id": block_id,
                "data_ref_id": "terminal",
                "subprotocol": TERMINAL_SUBPROTOCOL,
            }),
        )
        .await?;
    let mut stream = DataStream::open(endpoint.clone(), &ticket.ticket, TERMINAL_SUBPROTOCOL);

    let Some(DataEvent::Started { nonce }) = stream.events.recv().await else {
        bail!("the data stream did not start");
    };
    println!("data stream started");
    let mut demux = TerminalDemux::new(nonce);

    let _: serde_json::Value = client
        .call_block(
            "com.superlogical.terminal.write",
            session_id,
            block_id,
            json!({"data": "echo after-snapshot\n"}),
        )
        .await?;

    let deadline = tokio::time::sleep(Duration::from_millis(1500));
    tokio::pin!(deadline);
    let mut items = Vec::new();
    loop {
        tokio::select! {
            _ = &mut deadline => break,
            event = stream.events.recv() => match event {
                Some(DataEvent::Bytes(bytes)) => demux.push(&bytes, &mut items)?,
                Some(DataEvent::Closed(reason)) => { println!("data closed: {reason:?}"); break }
                Some(DataEvent::Started { .. }) | None => break,
            },
        }
    }

    let mut saw_snapshot = false;
    for item in &items {
        match item {
            TerminalItem::Snapshot(bytes) => {
                saw_snapshot = true;
                println!("snapshot: {} bytes", bytes.len());
                if let Some(path) = dump {
                    std::fs::write(path, bytes)?;
                    println!("saved the snapshot to {path}");
                }
            }
            TerminalItem::Output(bytes) => {
                println!(
                    "output: {} bytes: {:?}",
                    bytes.len(),
                    String::from_utf8_lossy(bytes).chars().take(120).collect::<String>()
                );
            }
            TerminalItem::Message(message) => println!("message: {message:?}"),
        }
    }
    if !saw_snapshot {
        bail!("the stream did not start with a snapshot");
    }
    Ok(())
}
