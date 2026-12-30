//! Stdio LSP binary (`kiseki-lsp`) for `.dmk` editor integration.

use std::collections::HashMap;
use std::sync::RwLock;

use kiseki_lsp::{
    LanguageKind, SemanticTokenKind, complete_dmk, complete_world, diagnose_dmk_with_path,
    diagnose_world, goto_definition_dmk, hover_dmk_with_path, hover_world, semantic_tokens,
    signature_help_dmk,
};
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::{
    CompletionOptions, CompletionParams, CompletionResponse, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, GotoDefinitionParams,
    GotoDefinitionResponse, Hover, HoverParams, HoverProviderCapability, InitializeParams,
    InitializeResult, InitializedParams, OneOf, SemanticToken, SemanticTokenType, SemanticTokens,
    SemanticTokensFullOptions, SemanticTokensLegend, SemanticTokensOptions, SemanticTokensParams,
    SemanticTokensResult, SemanticTokensServerCapabilities, ServerCapabilities, ServerInfo,
    SignatureHelp, SignatureHelpOptions, SignatureHelpParams, TextDocumentSyncCapability,
    TextDocumentSyncKind, Url,
};
use tower_lsp::{Client, LanguageServer, LspService, Server};

struct KisekiLspBackend {
    client: Client,
    documents: RwLock<HashMap<Url, String>>,
}

const SEMANTIC_TOKEN_TYPES: [SemanticTokenType; 7] = [
    SemanticTokenType::COMMENT,
    SemanticTokenType::KEYWORD,
    SemanticTokenType::STRING,
    SemanticTokenType::NUMBER,
    SemanticTokenType::TYPE,
    SemanticTokenType::PROPERTY,
    SemanticTokenType::FUNCTION,
];

const fn semantic_token_type_index(kind: SemanticTokenKind) -> u32 {
    match kind {
        SemanticTokenKind::Comment => 0,
        SemanticTokenKind::Keyword => 1,
        SemanticTokenKind::String => 2,
        SemanticTokenKind::Number => 3,
        SemanticTokenKind::Title => 4,
        SemanticTokenKind::Attr => 5,
        SemanticTokenKind::Built => 6,
    }
}

fn encode_semantic_tokens(source: &str, lang: LanguageKind) -> Vec<SemanticToken> {
    let spans = semantic_tokens(source, lang);
    let mut data = Vec::with_capacity(spans.len());
    let mut prev_line = 0u32;
    let mut prev_start = 0u32;

    for span in spans {
        let length = span.end_col.saturating_sub(span.start_col);
        if length == 0 {
            continue;
        }
        let delta_line = span.line.saturating_sub(prev_line);
        let delta_start = if delta_line == 0 {
            span.start_col.saturating_sub(prev_start)
        } else {
            span.start_col
        };
        prev_line = span.line;
        prev_start = span.start_col;
        data.push(SemanticToken {
            delta_line,
            delta_start,
            length,
            token_type: semantic_token_type_index(span.kind),
            token_modifiers_bitset: 0,
        });
    }

    data
}

impl KisekiLspBackend {
    fn new(client: Client) -> Self {
        Self {
            client,
            documents: RwLock::new(HashMap::new()),
        }
    }

    async fn publish_for(&self, uri: Url, text: &str) {
        let diagnostics = if uri.path().ends_with(".world") {
            diagnose_world(text)
        } else {
            let file_path = uri
                .to_file_path()
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
            diagnose_dmk_with_path(text, file_path.as_deref())
        };
        self.client.publish_diagnostics(uri, diagnostics, None).await;
    }

    fn get_doc(&self, uri: &Url) -> Option<String> {
        self.documents
            .read()
            .ok()
            .and_then(|docs| docs.get(uri).cloned())
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for KisekiLspBackend {
    async fn initialize(&self, _: InitializeParams) -> Result<InitializeResult> {
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                completion_provider: Some(CompletionOptions {
                    trigger_characters: Some(vec![
                        ":".to_string(),
                        "(".to_string(),
                        ",".to_string(),
                        ".".to_string(),
                        "@".to_string(),
                    ]),
                    ..CompletionOptions::default()
                }),
                signature_help_provider: Some(SignatureHelpOptions {
                    trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
                    retrigger_characters: Some(vec![":".to_string()]),
                    ..SignatureHelpOptions::default()
                }),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                definition_provider: Some(OneOf::Left(true)),
                semantic_tokens_provider: Some(
                    SemanticTokensServerCapabilities::SemanticTokensOptions(
                        SemanticTokensOptions {
                            legend: SemanticTokensLegend {
                                token_types: SEMANTIC_TOKEN_TYPES.to_vec(),
                                token_modifiers: Vec::new(),
                            },
                            full: Some(SemanticTokensFullOptions::Bool(true)),
                            range: None,
                            ..SemanticTokensOptions::default()
                        },
                    ),
                ),
                ..ServerCapabilities::default()
            },
            server_info: Some(ServerInfo {
                name: "kiseki-lsp".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        self.client
            .log_message(tower_lsp::lsp_types::MessageType::INFO, "kiseki-lsp ready")
            .await;
    }

    async fn shutdown(&self) -> Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri;
        let text = params.text_document.text;
        if let Ok(mut docs) = self.documents.write() {
            docs.insert(uri.clone(), text.clone());
        }
        self.publish_for(uri, &text).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        if let Some(change) = params.content_changes.into_iter().last() {
            if let Ok(mut docs) = self.documents.write() {
                docs.insert(uri.clone(), change.text.clone());
            }
            self.publish_for(uri, &change.text).await;
        }
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        if let Ok(mut docs) = self.documents.write() {
            docs.remove(&uri);
        }
        self.client.publish_diagnostics(uri, Vec::new(), None).await;
    }

    async fn completion(&self, params: CompletionParams) -> Result<Option<CompletionResponse>> {
        let uri = &params.text_document_position.text_document.uri;
        let pos = params.text_document_position.position;
        let Some(text) = self.get_doc(uri) else {
            return Ok(None);
        };
        let items = if uri.path().ends_with(".world") {
            complete_world(&text, pos)
        } else {
            complete_dmk(&text, pos)
        };
        Ok(Some(CompletionResponse::Array(items)))
    }

    async fn signature_help(
        &self,
        params: SignatureHelpParams,
    ) -> Result<Option<SignatureHelp>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        if uri.path().ends_with(".world") {
            return Ok(None);
        }
        let Some(text) = self.get_doc(uri) else {
            return Ok(None);
        };
        Ok(signature_help_dmk(&text, pos))
    }

    async fn hover(&self, params: HoverParams) -> Result<Option<Hover>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.get_doc(uri) else {
            return Ok(None);
        };
        if uri.path().ends_with(".world") {
            Ok(hover_world(&text, pos))
        } else {
            let file_path = uri
                .to_file_path()
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"));
            Ok(hover_dmk_with_path(&text, pos, file_path.as_deref()))
        }
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> Result<Option<GotoDefinitionResponse>> {
        let uri = &params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;
        let Some(text) = self.get_doc(uri) else {
            return Ok(None);
        };
        Ok(goto_definition_dmk(&text, uri, pos).map(GotoDefinitionResponse::Scalar))
    }

    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> Result<Option<SemanticTokensResult>> {
        let uri = &params.text_document.uri;
        let Some(text) = self.get_doc(uri) else {
            return Ok(None);
        };
        let lang = if uri.path().ends_with(".world") {
            LanguageKind::World
        } else {
            LanguageKind::Dmk
        };
        let data = encode_semantic_tokens(&text, lang);
        Ok(Some(SemanticTokensResult::Tokens(SemanticTokens {
            result_id: None,
            data,
        })))
    }
}

#[tokio::main]
async fn main() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) = LspService::new(KisekiLspBackend::new);
    Server::new(stdin, stdout, socket).serve(service).await;
}
