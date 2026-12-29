//! Stdio LSP binary (`kiseki-lsp`) for `.dmk` editor integration.

use std::collections::HashMap;
use std::sync::RwLock;

use kiseki_lsp::{
    complete_dmk, complete_world, diagnose_dmk_with_path, diagnose_world, goto_definition_dmk,
    hover_dmk_with_path, hover_world, signature_help_dmk,
};
use tower_lsp::jsonrpc::Result;
use tower_lsp::lsp_types::{
    CompletionOptions, CompletionParams, CompletionResponse, DidChangeTextDocumentParams,
    DidCloseTextDocumentParams, DidOpenTextDocumentParams, GotoDefinitionParams,
    GotoDefinitionResponse, Hover, HoverParams, HoverProviderCapability, InitializeParams,
    InitializeResult, InitializedParams, OneOf, ServerCapabilities, ServerInfo, SignatureHelp,
    SignatureHelpOptions, SignatureHelpParams, TextDocumentSyncCapability, TextDocumentSyncKind,
    Url,
};
use tower_lsp::{Client, LanguageServer, LspService, Server};

struct KisekiLspBackend {
    client: Client,
    documents: RwLock<HashMap<Url, String>>,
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
}

#[tokio::main]
async fn main() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) = LspService::new(KisekiLspBackend::new);
    Server::new(stdin, stdout, socket).serve(service).await;
}
