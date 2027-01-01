//! GenAI semantic convention constants (pinned to v0.1.0 + safe-main layer).
//!
//! Keeping attribute and operation names in one place prevents the `gen_ai.*`
//! strings from drifting between the agent runtime, the broker and the tests.

/// Default schema URL for the pinned GenAI semconv release.
pub const SCHEMA_URL: &str = "https://opentelemetry.io/schemas/semconv-genai-dev/0.1.0-dev";

/// `gen_ai.operation.name` values used by HarnessOS.
pub const OPERATION_CHAT: &str = "chat";
pub const OPERATION_INVOKE_AGENT: &str = "invoke_agent";
pub const OPERATION_INVOKE_WORKFLOW: &str = "invoke_workflow";
pub const OPERATION_INVOKE_RUNNER: &str = "invoke_runner";
pub const OPERATION_EXECUTE_TOOL: &str = "execute_tool";
pub const OPERATION_EMBEDDINGS: &str = "embeddings";
pub const OPERATION_RETRIEVAL: &str = "retrieval";

/// GenAI span and metric attribute names.
pub const ATTR_OPERATION_NAME: &str = "gen_ai.operation.name";
pub const ATTR_PROVIDER_NAME: &str = "gen_ai.provider.name";
pub const ATTR_REQUEST_MODEL: &str = "gen_ai.request.model";
pub const ATTR_REQUEST_STREAM: &str = "gen_ai.request.stream";
pub const ATTR_REQUEST_MAX_TOKENS: &str = "gen_ai.request.max_tokens";
pub const ATTR_REQUEST_TEMPERATURE: &str = "gen_ai.request.temperature";
pub const ATTR_REQUEST_TOP_P: &str = "gen_ai.request.top_p";
pub const ATTR_REQUEST_TOP_K: &str = "gen_ai.request.top_k";
pub const ATTR_REQUEST_REASONING_LEVEL: &str = "gen_ai.request.reasoning.level";
pub const ATTR_REQUEST_SERVICE_TIER: &str = "gen_ai.request.service_tier";
pub const ATTR_RESPONSE_ID: &str = "gen_ai.response.id";
pub const ATTR_RESPONSE_MODEL: &str = "gen_ai.response.model";
pub const ATTR_RESPONSE_FINISH_REASONS: &str = "gen_ai.response.finish_reasons";
pub const ATTR_RESPONSE_TIME_TO_FIRST_CHUNK: &str = "gen_ai.response.time_to_first_chunk";
pub const ATTR_RESPONSE_CACHED: &str = "gen_ai.response.cached";
pub const ATTR_RESPONSE_SERVICE_TIER: &str = "gen_ai.response.service_tier";
pub const ATTR_AGENT_NAME: &str = "gen_ai.agent.name";
pub const ATTR_AGENT_ID: &str = "gen_ai.agent.id";
pub const ATTR_AGENT_DESCRIPTION: &str = "gen_ai.agent.description";
pub const ATTR_AGENT_VERSION: &str = "gen_ai.agent.version";
pub const ATTR_AGENT_INVOCATION_ROOT: &str = "gen_ai.agent.invocation.root";
pub const ATTR_CONVERSATION_ID: &str = "gen_ai.conversation.id";
pub const ATTR_CONVERSATION_COMPACTED: &str = "gen_ai.conversation.compacted";
pub const ATTR_TOOL_NAME: &str = "gen_ai.tool.name";
pub const ATTR_TOOL_TYPE: &str = "gen_ai.tool.type";
pub const ATTR_TOOL_CALL_ID: &str = "gen_ai.tool.call.id";
pub const ATTR_TOOL_DESCRIPTION: &str = "gen_ai.tool.description";
pub const ATTR_TOOL_CALL_ARGUMENTS: &str = "gen_ai.tool.call.arguments";
pub const ATTR_TOOL_CALL_RESULT: &str = "gen_ai.tool.call.result";
pub const ATTR_USAGE_INPUT_TOKENS: &str = "gen_ai.usage.input_tokens";
pub const ATTR_USAGE_OUTPUT_TOKENS: &str = "gen_ai.usage.output_tokens";
pub const ATTR_USAGE_CACHE_READ_INPUT_TOKENS: &str = "gen_ai.usage.cache_read.input_tokens";
pub const ATTR_USAGE_CACHE_WRITE_INPUT_TOKENS: &str = "gen_ai.usage.cache_write.input_tokens";
pub const ATTR_USAGE_REASONING_OUTPUT_TOKENS: &str = "gen_ai.usage.reasoning.output_tokens";
pub const ATTR_TOKEN_MODALITY: &str = "gen_ai.token.modality";
pub const ATTR_TRANSFER_MODE: &str = "gen_ai.transfer.mode";
pub const ATTR_TRANSFER_TARGET_NAME: &str = "gen_ai.transfer.target.name";
pub const ATTR_ERROR_TYPE: &str = "error.type";
pub const ATTR_SERVER_ADDRESS: &str = "server.address";
pub const ATTR_SERVER_PORT: &str = "server.port";
pub const ATTR_PROCESS_EXECUTABLE_NAME: &str = "process.executable.name";
pub const ATTR_PROCESS_EXECUTABLE_PATH: &str = "process.executable.path";
pub const ATTR_PROCESS_EXIT_CODE: &str = "process.exit.code";

/// Well-known `gen_ai.provider.name` values.
pub const PROVIDER_DEEPSEEK: &str = "deepseek";
pub const PROVIDER_OPENAI: &str = "openai";
pub const PROVIDER_ANTHROPIC: &str = "anthropic";
pub const PROVIDER_GEMINI: &str = "gcp.gemini";
pub const PROVIDER_VERTEX_AI: &str = "gcp.vertex_ai";
pub const PROVIDER_GCP_GEN_AI: &str = "gcp.gen_ai";
pub const PROVIDER_OLLAMA: &str = "ollama";
pub const PROVIDER_MISTRAL: &str = "mistral";
pub const PROVIDER_LLAMACPP: &str = "llamacpp";
pub const PROVIDER_DOCKER_MODEL_RUNNER: &str = "docker_model_runner";

/// Map a HarnessOS model profile to the closest `gen_ai.provider.name`.
///
/// `protocol` is the wire adapter (`local`, `dmr`, `openai`, `anthropic`,
/// `gemini`), `provider_label` is the user-facing provider label from the
/// profile, and `base_url` disambiguates OpenAI-compatible endpoints.
pub fn provider_name(protocol: &str, provider_label: &str, base_url: &str) -> String {
    let label = provider_label.trim().to_ascii_lowercase();
    let host = base_url.to_ascii_lowercase();
    match protocol {
        "anthropic" => PROVIDER_ANTHROPIC.to_string(),
        "gemini" => {
            if host.contains("generativelanguage.googleapis.com") {
                PROVIDER_GEMINI.to_string()
            } else if host.contains("aiplatform.googleapis.com") {
                PROVIDER_VERTEX_AI.to_string()
            } else {
                PROVIDER_GCP_GEN_AI.to_string()
            }
        }
        "local" => {
            if label.contains("ollama") {
                PROVIDER_OLLAMA.to_string()
            } else {
                PROVIDER_LLAMACPP.to_string()
            }
        }
        "dmr" => PROVIDER_DOCKER_MODEL_RUNNER.to_string(),
        "openai" => {
            if label.contains("deepseek") || host.contains("api.deepseek.com") {
                PROVIDER_DEEPSEEK.to_string()
            } else if label.contains("mistral") || host.contains("mistral.ai") {
                PROVIDER_MISTRAL.to_string()
            } else if label.contains("ollama") || host.contains("ollama") {
                PROVIDER_OLLAMA.to_string()
            } else {
                PROVIDER_OPENAI.to_string()
            }
        }
        _ => {
            // Custom/unknown adapter: keep a low-cardinality, documented label.
            if label.is_empty() {
                "unknown".to_string()
            } else {
                label
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_openai_deepseek_and_local() {
        assert_eq!(
            provider_name("openai", "DeepSeek", "https://api.deepseek.com/v1"),
            PROVIDER_DEEPSEEK
        );
        assert_eq!(
            provider_name("openai", "OpenAI", "https://api.openai.com/v1"),
            PROVIDER_OPENAI
        );
        assert_eq!(provider_name("local", "Local", ""), PROVIDER_LLAMACPP);
        assert_eq!(provider_name("local", "Ollama", ""), PROVIDER_OLLAMA);
        assert_eq!(
            provider_name("dmr", "Docker Model Runner", ""),
            PROVIDER_DOCKER_MODEL_RUNNER
        );
    }

    #[test]
    fn maps_gemini_endpoints() {
        assert_eq!(
            provider_name(
                "gemini",
                "Gemini",
                "https://generativelanguage.googleapis.com"
            ),
            PROVIDER_GEMINI
        );
        assert_eq!(
            provider_name("gemini", "Vertex", "https://aiplatform.googleapis.com"),
            PROVIDER_VERTEX_AI
        );
        assert_eq!(provider_name("gemini", "Gemini", ""), PROVIDER_GCP_GEN_AI);
    }

    #[test]
    fn maps_anthropic() {
        assert_eq!(
            provider_name("anthropic", "Anthropic", ""),
            PROVIDER_ANTHROPIC
        );
    }
}
