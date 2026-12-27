//! A minimal MCP client over a child process with a cleared environment (no API keys).

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use concordia_testkit::golden::RgbaImage;
use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientConfig, ReadResourceRequestParams,
    ResourceContents, Tool,
};
use rmcp::service::{NotificationContext, RoleClient, RunningService};
use rmcp::transport::TokioChildProcess;
use serde_json::Value;

/// A tool call that returned `isError: true`.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolError {
    /// The text content (message, suggestions, see).
    pub text: String,
    /// Structured error data, if any.
    pub data: Option<Value>,
}

/// The client's handler: its info, and a count of `notifications/tools/list_changed`.
#[derive(Clone)]
struct Handler {
    info: ClientConfig,
    tools_changed: Arc<tokio::sync::watch::Sender<u64>>,
}

impl rmcp::ClientHandler for Handler {
    fn get_info(&self) -> ClientConfig {
        self.info.clone()
    }

    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.tools_changed.send_modify(|n| *n += 1);
    }
}

/// The variables a server needs. Windows loads its system libraries (sockets, random numbers)
/// through `SystemRoot`, and finds the temporary folder in `TEMP` and `TMP`.
const NEEDED: [&str; 6] = ["PATH", "HOME", "SLANG_DIR", "SystemRoot", "TEMP", "TMP"];

/// This process's environment without anything a server doesn't need (API keys above all):
/// [`NEEDED`] and `CONCORDIA_*`.
pub fn clean_env() -> Vec<(OsString, OsString)> {
    // By name, not by listing: Windows spells some differently (`Path`) but looks up either way.
    let needed = NEEDED
        .iter()
        .filter_map(|key| Some((OsString::from(key), std::env::var_os(key)?)));
    let own =
        std::env::vars_os().filter(|(key, _)| key.to_string_lossy().starts_with("CONCORDIA_"));
    needed.chain(own).collect()
}

/// A running MCP server child process plus a connected client.
pub struct McpClient {
    service: RunningService<RoleClient, Handler>,
    tools_changed: tokio::sync::watch::Receiver<u64>,
}

impl McpClient {
    /// Spawns `bin args...` with only [`clean_env`] in its environment (no API keys reach the
    /// server).
    pub async fn spawn(bin: &Path, args: &[&str]) -> Result<Self, String> {
        Self::spawn_with(bin, args, ClientConfig::default()).await
    }

    /// Like [`McpClient::spawn`] with custom client info (e.g. an older protocol version).
    pub async fn spawn_with(bin: &Path, args: &[&str], info: ClientConfig) -> Result<Self, String> {
        let mut command = tokio::process::Command::new(bin);
        command.args(args).env_clear().envs(clean_env());
        let (transport, _stderr) = TokioChildProcess::builder(command)
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        let (sender, tools_changed) = tokio::sync::watch::channel(0);
        let handler = Handler {
            info,
            tools_changed: Arc::new(sender),
        };
        let service = handler
            .serve(transport)
            .await
            .map_err(|e| format!("handshake: {e}"))?;
        Ok(Self {
            service,
            tools_changed,
        })
    }

    /// How many `notifications/tools/list_changed` arrived so far.
    pub fn tools_changed_count(&self) -> u64 {
        *self.tools_changed.borrow()
    }

    /// Waits up to `timeout` for a `notifications/tools/list_changed` after the `seen`-th one;
    /// the new count, or an error naming the wait.
    pub async fn tools_changed_after(&self, seen: u64, timeout: Duration) -> Result<u64, String> {
        let mut rx = self.tools_changed.clone();
        let wait = rx.wait_for(|n| *n > seen);
        match tokio::time::timeout(timeout, wait).await {
            Ok(Ok(n)) => Ok(*n),
            Ok(Err(_)) => Err("the client stopped".to_owned()),
            Err(_) => Err(format!("no tools/list_changed within {timeout:?}")),
        }
    }

    /// The server's `initialize` result (capabilities, server info, instructions).
    pub fn server_info(&self) -> Option<std::sync::Arc<rmcp::model::ServerPeerInfo>> {
        self.service.peer_info()
    }

    /// Every tool, in server order.
    pub async fn tools(&self) -> Vec<Tool> {
        self.service.list_all_tools().await.expect("tools/list")
    }

    /// Calls a tool; `Ok` carries the structured result.
    pub async fn call(&self, tool: &str, arguments: Value) -> Result<Value, ToolError> {
        let result = self.call_raw(tool, arguments).await;
        let text = result
            .content
            .iter()
            .filter_map(|c| c.as_text().map(|t| t.text.clone()))
            .collect::<Vec<_>>()
            .join("\n");
        match result.is_error {
            Some(true) => Err(ToolError {
                text,
                data: result.structured_content,
            }),
            _ => Ok(result.structured_content.unwrap_or(Value::Null)),
        }
    }

    /// Calls a tool and returns the whole MCP result (content items such as images included).
    pub async fn call_raw(&self, tool: &str, arguments: Value) -> CallToolResult {
        let Value::Object(arguments) = arguments else {
            panic!("tool arguments must be an object")
        };
        let params = CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments);
        self.service
            .call_tool(params)
            .await
            .unwrap_or_else(|e| panic!("{tool}: protocol error {e}"))
    }

    /// `capture_screenshot` with `arguments`, its image decoded; the tool's error text otherwise.
    pub async fn screenshot(&self, arguments: Value) -> Result<RgbaImage, String> {
        use base64::Engine as _;
        let result = self.call_raw("capture_screenshot", arguments).await;
        let text = || {
            let texts = result.content.iter().filter_map(|c| c.as_text());
            texts
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        };
        if result.is_error == Some(true) {
            return Err(format!("capture_screenshot: {}", text()));
        }
        let data = result
            .content
            .iter()
            .find_map(|c| c.as_image())
            .ok_or_else(|| format!("capture_screenshot returned no image: {}", text()))?;
        let png = base64::engine::general_purpose::STANDARD
            .decode(&data.data)
            .map_err(|e| format!("capture_screenshot: {e}"))?;
        RgbaImage::from_png(&png).map_err(|e| format!("capture_screenshot: {e}"))
    }

    /// Reads a text resource.
    pub async fn read(&self, uri: &str) -> String {
        let result = self
            .service
            .read_resource(ReadResourceRequestParams::new(uri))
            .await
            .expect("resources/read");
        match result.contents.into_iter().next() {
            Some(ResourceContents::TextResourceContents { text, .. }) => text,
            other => panic!("{uri}: expected text contents, got {other:?}"),
        }
    }

    /// The server's advertised name.
    pub fn server_name(&self) -> Option<String> {
        self.service
            .peer_info()
            .and_then(|info| info.server_info.as_ref().map(|s| s.name.clone()))
    }

    /// Stops the client and the child process.
    pub async fn shutdown(self) {
        let _ = self.service.cancel().await;
    }
}
