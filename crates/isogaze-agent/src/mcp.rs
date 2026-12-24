use std::path::Path;

use isogaze_core::graph::CancellationToken;
use rmcp::{
    RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::{Value, json};

use crate::{Agent, ErrorCode, ToolError, about, definitions, pictures::base64};

struct Server(Agent);

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = definitions()
            .into_iter()
            .map(|entry| {
                let mut tool = Tool::new(
                    entry.name,
                    format!(
                        "{} v{} ({:?}, {:?}). {}",
                        entry.name,
                        entry.version,
                        entry.cost,
                        entry.side_effects,
                        about(entry.name)
                    )
                    .trim_end_matches(". ")
                    .to_owned(),
                    entry
                        .input_schema
                        .as_object()
                        .expect("tool args are objects")
                        .clone(),
                );
                tool.output_schema = Some(
                    entry
                        .output_schema
                        .as_object()
                        .expect("tool results are objects")
                        .clone()
                        .into(),
                );
                tool
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if let Some(peer) = context.peer.peer_info() {
            let client = &peer.client_info;
            self.0
                .identify_client(format!("{} {}", client.name, client.version));
        }
        let token = CancellationToken::default();
        let cancel_token = token.clone();
        let cancelled = context.ct.clone();
        let cancel = tokio::spawn(async move {
            cancelled.cancelled().await;
            cancel_token.cancel();
        });
        let _cancel = AbortOnDrop(cancel);
        let result = self
            .0
            .call_with_token(
                &request.name,
                Value::Object(request.arguments.unwrap_or_default()),
                token,
            )
            .await;
        let response = match result {
            Ok(value) => {
                let mut result = CallToolResult::structured(json!(value));
                if let Some(picture) = value.picture {
                    result
                        .content
                        .push(ContentBlock::image(base64(&picture), "image/png"));
                }
                result
            }
            Err(error) => CallToolResult::structured_error(json!(error)),
        };
        Ok(response.into())
    }
}

pub fn serve(project: impl AsRef<Path>) -> Result<(), ToolError> {
    let agent = Agent::open(project)?;
    let runtime = tokio::runtime::Runtime::new().map_err(ToolError::io)?;
    runtime.block_on(async move {
        let server = Server(agent.clone())
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))?;
        let result = server
            .waiting()
            .await
            .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()));
        agent.shutdown().await;
        result.map(|_| ())
    })
}
