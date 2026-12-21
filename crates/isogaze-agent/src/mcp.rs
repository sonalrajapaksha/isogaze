use std::{path::Path, time::Duration};

use isogaze_core::graph::CancellationToken;
use rmcp::{
    RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ErrorData, ListToolsResult,
        PaginatedRequestParams, ProgressNotificationParam, ServerCapabilities, ServerConfig, Tool,
    },
    service::RequestContext,
};
use serde_json::{Value, json};

use crate::{Agent, ErrorCode, ToolError, definitions};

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
                        "{} v{} ({:?}, {:?})",
                        entry.name, entry.version, entry.cost, entry.side_effects
                    ),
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
                if let Some(job_id) = value.data["job_id"]
                    .as_u64()
                    .filter(|id| *id == value.request_id)
                {
                    let agent = self.0.clone();
                    tokio::spawn(async move {
                        let progress = context.meta.get_progress_token();
                        if let Some(progress) = progress {
                            let _ = context
                                .peer
                                .notify_progress(
                                    ProgressNotificationParam::new(progress.clone(), 0.0)
                                        .with_total(1.0)
                                        .with_message("Running"),
                                )
                                .await;
                            while agent.job_active(job_id) {
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                            let _ = context
                                .peer
                                .notify_progress(
                                    ProgressNotificationParam::new(progress, 1.0)
                                        .with_total(1.0)
                                        .with_message("Finished"),
                                )
                                .await;
                        }
                    });
                }
                CallToolResult::structured(json!(value))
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
